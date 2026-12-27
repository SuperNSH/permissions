use std::{
    collections::HashMap,
    ffi::CString,
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use async_io::Timer;
use tokio::sync::oneshot;
use zbus::{
    Connection, DBusError, OwnedFd, OwnedObjectPath, OwnedVariant, Proxy, Structure, Variant,
    connection::Builder, export::ordered_stream::OrderedStreamExt,
};

use crate::error::{ErrorKind, PermissionsError};

use super::{
    Answer, Bus, LinuxRaw, LocationService, Panel, Portal,
    sandbox::{Flatpak, Sandbox, snap_confined},
};

const CALL_BOUND: Duration = Duration::from_secs(5);
const ANSWER_BOUND: Duration = Duration::from_secs(120);
// why: GeoClue waits 5 seconds for an agent before it answers Start, so a 5 second bound races that answer.
const GEOCLUE_BOUND: Duration = Duration::from_secs(10);
const NOTIFICATION_VERSION_THAT_CHECKS_FIRST: u32 = 2;

const DESKTOP: &str = "org.freedesktop.portal.Desktop";
const DESKTOP_PATH: &str = "/org/freedesktop/portal/desktop";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
const CAMERA: &str = "org.freedesktop.portal.Camera";
const LOCATION: &str = "org.freedesktop.portal.Location";
const BACKGROUND: &str = "org.freedesktop.portal.Background";
const NOTIFICATION: &str = "org.freedesktop.portal.Notification";
const GEOCLUE: &str = "org.freedesktop.GeoClue2";

type Options<'a> = HashMap<&'static str, Variant<'a>>;
type Results = HashMap<String, OwnedVariant>;

#[derive(Debug, Clone)]
pub(super) struct Environment {
    pub(super) session: Option<String>,
    pub(super) system: Option<String>,
    pub(super) flatpak_info: PathBuf,
    pub(super) apparmor: Vec<PathBuf>,
    pub(super) snap: bool,
    pub(super) devices: PathBuf,
    pub(super) snapctl: PathBuf,
    pub(super) system_settings: PathBuf,
    pub(super) desktop: String,
    pub(super) app_name: String,
}

pub(super) struct NativeLinux {
    environment: Arc<Environment>,
}

impl NativeLinux {
    pub(super) fn new(environment: Environment) -> Self {
        Self {
            environment: Arc::new(environment),
        }
    }

    pub(super) fn from_environment() -> Self {
        Self::new(Environment {
            session: None,
            system: None,
            flatpak_info: "/.flatpak-info".into(),
            apparmor: vec![
                "/proc/self/attr/apparmor/current".into(),
                "/proc/self/attr/current".into(),
            ],
            snap: std::env::var_os("SNAP").is_some(),
            devices: "/dev".into(),
            snapctl: "snapctl".into(),
            system_settings: "systemsettings".into(),
            desktop: std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
            app_name: std::env::current_exe()
                .ok()
                .and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
                .unwrap_or_default(),
        })
    }

    fn run<T: Send + 'static>(
        &self,
        work: impl AsyncFnOnce(&Environment, oneshot::Receiver<()>) -> Result<T, PermissionsError>
        + Send
        + 'static,
    ) -> Answer<'static, T> {
        let environment = Arc::clone(&self.environment);
        let (answered, listening) = oneshot::channel();
        let (alive, dropped) = oneshot::channel::<()>();
        let spawned = thread::Builder::new()
            .name("nsh-permissions-linux".to_owned())
            .spawn(move || {
                let _ = answered.send(zbus::block_on(work(&environment, dropped)));
            });
        Box::pin(async move {
            let _alive = alive;
            if spawned.is_err() {
                return Err(failure(ErrorKind::Backend));
            }
            listening
                .await
                .unwrap_or_else(|_| Err(failure(ErrorKind::Backend)))
        })
    }
}

fn failure(kind: ErrorKind) -> PermissionsError {
    PermissionsError::new(kind)
}

fn backend(_error: zbus::Error) -> PermissionsError {
    failure(ErrorKind::Backend)
}

fn error_name(error: &zbus::Error) -> (String, String) {
    match error {
        zbus::Error::MethodError(name, description, _) => {
            (name.to_string(), description.clone().unwrap_or_default())
        }
        zbus::Error::FDO(error) => (
            error.name().to_string(),
            error.description().unwrap_or_default().to_owned(),
        ),
        _ => (String::new(), String::new()),
    }
}

fn is_missing(name: &str) -> bool {
    matches!(
        name,
        "org.freedesktop.DBus.Error.ServiceUnknown"
            | "org.freedesktop.DBus.Error.NameHasNoOwner"
            | "org.freedesktop.DBus.Error.UnknownObject"
            | "org.freedesktop.DBus.Error.UnknownInterface"
            | "org.freedesktop.DBus.Error.UnknownMethod"
    )
}

fn refusal(error: &zbus::Error) -> Result<Portal, PermissionsError> {
    let (name, description) = error_name(error);
    match name.as_str() {
        "org.freedesktop.portal.Error.NotAllowed" if description.contains("disabled") => {
            Ok(Portal::SwitchedOff)
        }
        "org.freedesktop.portal.Error.NotAllowed" => Ok(Portal::Refused),
        "org.freedesktop.portal.Error.Failed" => Ok(Portal::SwitchedOff),
        name if is_missing(name) => Err(failure(ErrorKind::ServiceDisabled)),
        _ => Ok(Portal::Failed),
    }
}

impl Environment {
    async fn connect(&self, bus: Bus) -> Result<Connection, PermissionsError> {
        self.connect_bounded(bus, CALL_BOUND).await
    }

    async fn connect_bounded(
        &self,
        bus: Bus,
        bound: Duration,
    ) -> Result<Connection, PermissionsError> {
        let builder = match bus {
            Bus::Session => match &self.session {
                Some(address) => Builder::address(address.as_str()),
                None => Builder::session(),
            },
            Bus::System => match &self.system {
                Some(address) => Builder::address(address.as_str()),
                None => Builder::system(),
            },
        };
        builder
            .method_timeout(bound)
            .build()
            .await
            .map_err(|_| failure(ErrorKind::ServiceDisabled))
    }
}

async fn portal<'a>(
    connection: &Connection,
    interface: &'static str,
) -> Result<Proxy<'a>, PermissionsError> {
    Proxy::new(connection, DESKTOP, DESKTOP_PATH, interface)
        .await
        .map_err(backend)
}

async fn portal_version(
    connection: &Connection,
    interface: &str,
) -> Result<Option<u32>, PermissionsError> {
    let properties = portal(connection, "org.freedesktop.DBus.Properties").await?;
    match properties
        .call::<_, _, OwnedVariant>("Get", &(interface, "version"))
        .await
    {
        Ok(value) => value
            .downcast_ref::<u32>()
            .map(Some)
            .map_err(|_| failure(ErrorKind::Backend)),
        Err(error) => {
            let (name, _) = error_name(&error);
            if is_missing(&name) || name == "org.freedesktop.DBus.Error.InvalidArgs" {
                Ok(None)
            } else {
                Err(backend(error))
            }
        }
    }
}

fn handle_token() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "nsh_permissions_{}_{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn request_path(connection: &Connection, token: &str) -> String {
    let sender = connection
        .unique_name()
        .map(|name| name.trim_start_matches(':').replace('.', "_"))
        .unwrap_or_default();
    format!("{DESKTOP_PATH}/request/{sender}/{token}")
}

enum Failure {
    Call(zbus::Error),
    Lost,
    Late,
}

impl From<zbus::Error> for Failure {
    fn from(error: zbus::Error) -> Self {
        Self::Call(error)
    }
}

async fn respond<B>(
    connection: &Connection,
    interface: &'static str,
    method: &'static str,
    token: &str,
    body: &B,
    dropped: oneshot::Receiver<()>,
) -> Result<(u32, Results), Failure>
where
    B: serde::Serialize + zbus::wire::DynamicType,
{
    let expected = request_path(connection, token);
    let mut request = Proxy::new(connection, DESKTOP, expected.clone(), REQUEST).await?;
    let mut responses = request.receive_signal("Response").await?;
    let desktop = Proxy::new(connection, DESKTOP, DESKTOP_PATH, interface).await?;
    let handle: OwnedObjectPath = desktop.call(method, body).await?;
    if handle.as_str() != expected {
        request = Proxy::new(connection, DESKTOP, handle, REQUEST).await?;
        responses = request.receive_signal("Response").await?;
    }
    let failure = tokio::select! {
        biased;
        message = responses.next() => {
            let message = message.ok_or(Failure::Lost)?;
            return Ok(message.body().deserialize::<(u32, Results)>()?);
        }
        _ = dropped => Failure::Lost,
        _ = Timer::after(ANSWER_BOUND) => Failure::Late,
    };
    let _ = request.call::<_, _, ()>("Close", &()).await;
    Err(failure)
}

fn settle(
    answer: Result<(u32, Results), Failure>,
    read: impl FnOnce(u32, Results) -> Portal,
) -> Result<Portal, PermissionsError> {
    match answer {
        Ok((code, results)) => Ok(read(code, results)),
        Err(Failure::Call(error)) => refusal(&error),
        Err(Failure::Lost) => Err(failure(ErrorKind::Backend)),
        Err(Failure::Late) => Err(failure(ErrorKind::Timeout)),
    }
}

fn accessible(path: &Path) -> bool {
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `path` is a valid C string for the duration of the call.
    unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK) == 0 }
}

fn is_camera(name: &str) -> bool {
    name.strip_prefix("video")
        .is_some_and(|index| !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit()))
}

fn exit_answer(mut command: Command) -> Result<bool, PermissionsError> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| failure(ErrorKind::Backend))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return match status.code() {
                    Some(0) => Ok(true),
                    Some(1) => Ok(false),
                    _ => Err(failure(ErrorKind::Backend)),
                };
            }
            Ok(None) if started.elapsed() < CALL_BOUND => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(failure(ErrorKind::Timeout));
            }
        }
    }
}

fn gnome_panel(panel: Panel) -> (&'static str, Option<&'static str>) {
    match panel {
        Panel::Camera => ("privacy", Some("camera")),
        Panel::Location => ("privacy", Some("location")),
        Panel::Sound => ("sound", None),
        Panel::Notifications => ("notifications", None),
        Panel::Bluetooth => ("bluetooth", None),
    }
}

fn kde_module(panel: Panel) -> Option<&'static str> {
    match panel {
        Panel::Sound => Some("kcm_pulseaudio"),
        Panel::Notifications => Some("kcm_notifications"),
        Panel::Bluetooth => Some("kcm_bluetooth"),
        Panel::Camera | Panel::Location => None,
    }
}

impl LinuxRaw for NativeLinux {
    fn sandbox(&self) -> Result<Sandbox, PermissionsError> {
        let environment = &self.environment;
        match fs::read_to_string(&environment.flatpak_info) {
            Ok(info) => Ok(Sandbox::Flatpak(Flatpak::parse(&info))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let confined = environment.snap
                    && environment
                        .apparmor
                        .iter()
                        .find_map(|path| fs::read_to_string(path).ok())
                        .is_some_and(|label| snap_confined(&label));
                Ok(if confined {
                    Sandbox::Snap
                } else {
                    Sandbox::Host
                })
            }
            Err(_) => Err(failure(ErrorKind::Backend)),
        }
    }

    fn camera_blocked(&self) -> Result<bool, PermissionsError> {
        let Ok(entries) = fs::read_dir(&self.environment.devices) else {
            return Ok(false);
        };
        let cameras: Vec<PathBuf> = entries
            .flatten()
            .filter(|entry| entry.file_name().to_str().is_some_and(is_camera))
            .map(|entry| entry.path())
            .collect();
        Ok(!cameras.is_empty() && !cameras.iter().any(|camera| accessible(camera)))
    }

    fn has_service(&self, bus: Bus, name: &'static str) -> Answer<'_, bool> {
        self.run(async move |environment, _| {
            let connection = environment.connect(bus).await?;
            let daemon = Proxy::new(
                &connection,
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
            )
            .await
            .map_err(backend)?;
            if daemon
                .call::<_, _, bool>("NameHasOwner", &(name,))
                .await
                .map_err(backend)?
            {
                return Ok(true);
            }
            let activatable: Vec<String> = daemon
                .call("ListActivatableNames", &())
                .await
                .map_err(backend)?;
            Ok(activatable.iter().any(|known| known == name))
        })
    }

    fn location_service(&self) -> Answer<'_, LocationService> {
        self.run(async move |environment, _| {
            let connection = environment
                .connect_bounded(Bus::System, GEOCLUE_BOUND)
                .await?;
            match start_geoclue(&connection, &environment.app_name).await {
                Ok(()) => Ok(LocationService::Ready),
                Err(error) => {
                    let (name, description) = error_name(&error);
                    if name.ends_with(".AccessDenied") {
                        Ok(if description.contains("configuration") {
                            LocationService::Forbidden
                        } else {
                            LocationService::Off
                        })
                    } else if is_missing(&name) {
                        Ok(LocationService::Off)
                    } else {
                        Err(backend(error))
                    }
                }
            }
        })
    }

    fn camera_state(&self) -> Answer<'_, Portal> {
        self.run(async move |environment, _| {
            let connection = environment.connect(Bus::Session).await?;
            let camera = portal(&connection, CAMERA).await?;
            match camera
                .call::<_, _, OwnedFd>("OpenPipeWireRemote", &(Options::new(),))
                .await
            {
                Ok(_) => Ok(Portal::Allowed),
                Err(error) => refusal(&error),
            }
        })
    }

    fn ask_camera(&self) -> Answer<'_, Portal> {
        self.run(async move |environment, dropped| {
            let connection = environment.connect(Bus::Session).await?;
            let token = handle_token();
            let options = Options::from([("handle_token", Variant::from(token.as_str()))]);
            let answer = respond(
                &connection,
                CAMERA,
                "AccessCamera",
                &token,
                &(options,),
                dropped,
            )
            .await;
            settle(answer, |code, _| match code {
                0 => Portal::Allowed,
                1 => Portal::Refused,
                _ => Portal::Failed,
            })
        })
    }

    fn has_location_portal(&self, background: bool) -> Answer<'_, bool> {
        self.run(async move |environment, _| {
            let connection = environment.connect(Bus::Session).await?;
            let needed: &[&str] = if background {
                &[LOCATION, BACKGROUND]
            } else {
                &[LOCATION]
            };
            for interface in needed {
                if portal_version(&connection, interface).await?.is_none() {
                    return Ok(false);
                }
            }
            Ok(true)
        })
    }

    fn ask_location(&self) -> Answer<'_, Portal> {
        self.run(async move |environment, dropped| {
            let connection = environment.connect(Bus::Session).await?;
            let location = portal(&connection, LOCATION).await?;
            let token = handle_token();
            let options = Options::from([("session_handle_token", Variant::from(token.as_str()))]);
            let session: OwnedObjectPath = match location.call("CreateSession", &(options,)).await {
                Ok(session) => session,
                Err(error) => return refusal(&error),
            };
            let token = handle_token();
            let options = Options::from([("handle_token", Variant::from(token.as_str()))]);
            let answer = respond(
                &connection,
                LOCATION,
                "Start",
                &token,
                &(&session, "", options),
                dropped,
            )
            .await;
            if let Ok(open) = Proxy::new(&connection, DESKTOP, session, SESSION).await {
                let _ = open.call::<_, _, ()>("Close", &()).await;
            }
            settle(answer, |code, _| match code {
                0 => Portal::Allowed,
                1 => Portal::Refused,
                _ => Portal::SwitchedOff,
            })
        })
    }

    fn ask_background(&self) -> Answer<'_, Portal> {
        self.run(async move |environment, dropped| {
            let connection = environment.connect(Bus::Session).await?;
            let token = handle_token();
            let options = Options::from([
                ("handle_token", Variant::from(token.as_str())),
                (
                    "reason",
                    Variant::from("Use your location while the app is in the background."),
                ),
                ("autostart", Variant::from(false)),
            ]);
            let answer = respond(
                &connection,
                BACKGROUND,
                "RequestBackground",
                &token,
                &("", options),
                dropped,
            )
            .await;
            settle(answer, |code, results| {
                let background = results
                    .get("background")
                    .and_then(|value| value.downcast_ref::<bool>().ok());
                match (code, background) {
                    (0, Some(true)) => Portal::Allowed,
                    (0, Some(false)) | (1, _) => Portal::Refused,
                    _ => Portal::Failed,
                }
            })
        })
    }

    fn notification_state(&self) -> Answer<'_, Portal> {
        self.run(async move |environment, _| {
            let connection = environment.connect(Bus::Session).await?;
            match portal_version(&connection, NOTIFICATION).await? {
                None => return Err(failure(ErrorKind::ServiceDisabled)),
                Some(version) if version < NOTIFICATION_VERSION_THAT_CHECKS_FIRST => {
                    return Ok(Portal::Failed);
                }
                Some(_) => {}
            }
            let notifications = portal(&connection, NOTIFICATION).await?;
            let id = "nsh-permissions-probe";
            // why: version 2 refuses a blocked app before it reads the notification, so an invalid one shows nothing.
            let invalid = Options::from([("title", Variant::from(0_u32))]);
            match notifications
                .call::<_, _, ()>("AddNotification", &(id, invalid))
                .await
            {
                Ok(()) => {
                    let _ = notifications
                        .call::<_, _, ()>("RemoveNotification", &(id,))
                        .await;
                    Ok(Portal::Allowed)
                }
                Err(error) => {
                    let (name, _) = error_name(&error);
                    if name == "org.freedesktop.portal.Error.NotAllowed" {
                        Ok(Portal::Refused)
                    } else if is_missing(&name) {
                        Err(failure(ErrorKind::ServiceDisabled))
                    } else if name.is_empty() || name == "org.freedesktop.DBus.Error.NoReply" {
                        Ok(Portal::Failed)
                    } else {
                        Ok(Portal::Allowed)
                    }
                }
            }
        })
    }

    fn snap_connected(&self, plug: &'static str) -> Answer<'_, bool> {
        self.run(async move |environment, _| {
            let mut snapctl = Command::new(&environment.snapctl);
            snapctl.args(["is-connected", plug]);
            exit_answer(snapctl)
        })
    }

    fn open_panel(&self, panel: Panel) -> Answer<'_, ()> {
        self.run(async move |environment, _| {
            let desktop = |name: &str| environment.desktop.split(':').any(|part| part == name);
            if desktop("GNOME") {
                open_gnome(environment, panel).await
            } else if desktop("KDE") {
                open_kde(environment, panel)
            } else {
                Err(failure(ErrorKind::UnsupportedPlatform))
            }
        })
    }
}

async fn start_geoclue(connection: &Connection, app_name: &str) -> zbus::Result<()> {
    let manager = Proxy::new(
        connection,
        GEOCLUE,
        "/org/freedesktop/GeoClue2/Manager",
        "org.freedesktop.GeoClue2.Manager",
    )
    .await?;
    let path: OwnedObjectPath = manager.call("GetClient", &()).await?;
    let client = Proxy::new(connection, GEOCLUE, path, "org.freedesktop.GeoClue2.Client").await?;
    client.set_property("DesktopId", app_name).await?;
    client.call::<_, _, ()>("Start", &()).await?;
    client.call::<_, _, ()>("Stop", &()).await
}

async fn open_gnome(environment: &Environment, panel: Panel) -> Result<(), PermissionsError> {
    let connection = environment.connect(Bus::Session).await?;
    let settings = Proxy::new(
        &connection,
        "org.gnome.Settings",
        "/org/gnome/Settings",
        "org.gtk.Actions",
    )
    .await
    .map_err(backend)?;
    let (name, page) = gnome_panel(panel);
    let pages: Vec<Variant<'_>> = page.into_iter().map(Variant::from).collect();
    let target = Variant::from(Structure::from((name, pages)));
    settings
        .call::<_, _, ()>("Activate", &("launch-panel", vec![target], Options::new()))
        .await
        .map_err(|error| {
            if is_missing(&error_name(&error).0) {
                failure(ErrorKind::UnsupportedPlatform)
            } else {
                backend(error)
            }
        })
}

fn open_kde(environment: &Environment, panel: Panel) -> Result<(), PermissionsError> {
    let Some(module) = kde_module(panel) else {
        return Err(failure(ErrorKind::UnsupportedPlatform));
    };
    match Command::new(&environment.system_settings)
        .arg(module)
        .stdin(Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            let _ = thread::Builder::new()
                .name("nsh-permissions-settings".to_owned())
                .spawn(move || child.wait());
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(failure(ErrorKind::UnsupportedPlatform))
        }
        Err(_) => Err(failure(ErrorKind::Backend)),
    }
}
