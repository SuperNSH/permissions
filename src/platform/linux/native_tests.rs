use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader},
    os::{fd, unix::fs::PermissionsExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use zbus::{
    Connection, ObjectServer, OwnedFd, OwnedObjectPath, OwnedVariant, Variant, connection::Builder,
    message::Header,
};

use super::{
    LinuxBridge,
    native::{Environment, NativeLinux},
};
use crate::{backend::PermissionBackend, error::ErrorKind, permission::Permission, status::Status};

const DESKTOP: &str = "org.freedesktop.portal.Desktop";
const DESKTOP_PATH: &str = "/org/freedesktop/portal/desktop";

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nsh-permissions-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str, content: &str, mode: u32) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Daemon {
    child: Child,
    address: String,
    folder: Folder,
}

impl Daemon {
    fn start() -> Self {
        let folder = Folder::new();
        let services = folder.0.join("services");
        fs::create_dir_all(&services).unwrap();
        let config = folder.file(
            "bus.conf",
            &format!(
                "<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen>\
                 <servicedir>{}</servicedir><policy context=\"default\">\
                 <allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/>\
                 <allow own=\"*\"/></policy></busconfig>",
                services.display()
            ),
            0o600,
        );
        let mut child = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--print-address", "--nofork"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("these tests need dbus-daemon on the PATH");
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        assert!(!address.trim().is_empty(), "dbus-daemon gave no address");
        Self {
            child,
            address: address.trim().to_owned(),
            folder,
        }
    }

    fn environment(&self) -> Environment {
        let missing = self.folder.0.join("absent");
        Environment {
            session: Some(self.address.clone()),
            system: Some(self.address.clone()),
            flatpak_info: missing.clone(),
            apparmor: vec![missing.clone()],
            snap: false,
            devices: missing.clone(),
            snapctl: missing.clone(),
            system_settings: missing,
            desktop: String::new(),
            app_name: "tests".to_owned(),
        }
    }

    fn flatpak(&self) -> Environment {
        let mut environment = self.environment();
        environment.flatpak_info = self.folder.file("flatpak-info", "[Context]\n", 0o600);
        environment
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn backend(environment: Environment) -> LinuxBridge<NativeLinux> {
    LinuxBridge::new(NativeLinux::new(environment))
}

#[derive(Debug, Default)]
struct Portals {
    camera_granted: bool,
    camera_locked: bool,
    camera_answer: u32,
    location_answer: u32,
    background: bool,
    notifications_refused: bool,
    old_notification_portal: bool,
    silent: bool,
    log: Vec<String>,
}

type Shared = Arc<Mutex<Portals>>;

fn state(shared: &Shared) -> std::sync::MutexGuard<'_, Portals> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.portal.Error")]
enum PortalError {
    #[zbus(error)]
    ZBus(zbus::Error),
    NotAllowed(String),
}

fn text(options: &HashMap<String, OwnedVariant>, key: &str) -> String {
    options[key].downcast_ref::<&str>().unwrap().to_owned()
}

fn request_path(header: &Header<'_>, options: &HashMap<String, OwnedVariant>) -> String {
    let sender = header
        .sender()
        .unwrap()
        .trim_start_matches(':')
        .replace('.', "_");
    format!(
        "{DESKTOP_PATH}/request/{sender}/{}",
        text(options, "handle_token")
    )
}

async fn respond(
    connection: &Connection,
    header: &Header<'_>,
    path: &str,
    code: u32,
    results: HashMap<&str, Variant<'_>>,
) -> OwnedObjectPath {
    connection
        .emit_signal(
            header.sender(),
            path,
            "org.freedesktop.portal.Request",
            "Response",
            &(code, results),
        )
        .await
        .unwrap();
    OwnedObjectPath::try_from(path).unwrap()
}

struct MockRequest(Shared);

#[zbus::interface(name = "org.freedesktop.portal.Request")]
impl MockRequest {
    fn close(&self) {
        state(&self.0).log.push("request closed".to_owned());
    }
}

struct MockSession(Shared);

#[zbus::interface(name = "org.freedesktop.portal.Session")]
impl MockSession {
    fn close(&self) {
        state(&self.0).log.push("session closed".to_owned());
    }
}

struct MockCamera(Shared);

#[zbus::interface(name = "org.freedesktop.portal.Camera")]
impl MockCamera {
    #[zbus(name = "AccessCamera")]
    async fn access_camera(
        &self,
        options: HashMap<String, OwnedVariant>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> Result<OwnedObjectPath, PortalError> {
        let path = request_path(&header, &options);
        let (locked, silent, code) = {
            let mut portals = state(&self.0);
            portals.log.push("AccessCamera".to_owned());
            (portals.camera_locked, portals.silent, portals.camera_answer)
        };
        if locked {
            return Err(PortalError::NotAllowed("Camera access disabled".to_owned()));
        }
        if silent {
            server
                .at(path.as_str(), MockRequest(Arc::clone(&self.0)))
                .await?;
            return Ok(OwnedObjectPath::try_from(path).unwrap());
        }
        state(&self.0).camera_granted = code == 0;
        Ok(respond(connection, &header, &path, code, HashMap::new()).await)
    }

    #[zbus(name = "OpenPipeWireRemote")]
    fn open_pipe_wire_remote(
        &self,
        _options: HashMap<String, OwnedVariant>,
    ) -> Result<OwnedFd, PortalError> {
        let portals = state(&self.0);
        if portals.camera_locked {
            Err(PortalError::NotAllowed("Camera access disabled".to_owned()))
        } else if portals.camera_granted {
            let null = fs::File::open("/dev/null").unwrap();
            Ok(OwnedFd::from(fd::OwnedFd::from(null)))
        } else {
            Err(PortalError::NotAllowed("Permission denied".to_owned()))
        }
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

struct MockLocation(Shared);

#[zbus::interface(name = "org.freedesktop.portal.Location")]
impl MockLocation {
    fn create_session(&self, options: HashMap<String, OwnedVariant>) -> OwnedObjectPath {
        state(&self.0).log.push("CreateSession".to_owned());
        let token = text(&options, "session_handle_token");
        OwnedObjectPath::try_from(format!("{DESKTOP_PATH}/session/mock/{token}")).unwrap()
    }

    async fn start(
        &self,
        session: OwnedObjectPath,
        _parent_window: String,
        options: HashMap<String, OwnedVariant>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> Result<OwnedObjectPath, PortalError> {
        server
            .at(session.as_str(), MockSession(Arc::clone(&self.0)))
            .await?;
        let code = state(&self.0).location_answer;
        let path = request_path(&header, &options);
        Ok(respond(connection, &header, &path, code, HashMap::new()).await)
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

struct MockBackground(Shared);

#[zbus::interface(name = "org.freedesktop.portal.Background")]
impl MockBackground {
    async fn request_background(
        &self,
        _parent_window: String,
        options: HashMap<String, OwnedVariant>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> OwnedObjectPath {
        let granted = {
            let mut portals = state(&self.0);
            let autostart = options["autostart"].downcast_ref::<bool>().unwrap();
            portals
                .log
                .push(format!("RequestBackground autostart={autostart}"));
            portals.background
        };
        let path = request_path(&header, &options);
        let results = HashMap::from([("background", Variant::from(granted))]);
        respond(connection, &header, &path, 0, results).await
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        2
    }
}

struct MockNotification(Shared);

#[zbus::interface(name = "org.freedesktop.portal.Notification")]
impl MockNotification {
    fn add_notification(
        &self,
        _id: String,
        _notification: HashMap<String, OwnedVariant>,
    ) -> Result<(), PortalError> {
        let portals = state(&self.0);
        if portals.notifications_refused && !portals.old_notification_portal {
            Err(PortalError::NotAllowed("Permission denied".to_owned()))
        } else {
            Err(PortalError::ZBus(
                zbus::fdo::Error::InvalidArgs("invalid title".to_owned()).into(),
            ))
        }
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        if state(&self.0).old_notification_portal {
            1
        } else {
            2
        }
    }
}

async fn portals(daemon: &Daemon, portals: Portals) -> (Connection, Shared) {
    let shared = Arc::new(Mutex::new(portals));
    let connection = Builder::address(daemon.address.as_str())
        .name(DESKTOP)
        .serve_at(DESKTOP_PATH, MockCamera(Arc::clone(&shared)))
        .serve_at(DESKTOP_PATH, MockLocation(Arc::clone(&shared)))
        .serve_at(DESKTOP_PATH, MockBackground(Arc::clone(&shared)))
        .serve_at(DESKTOP_PATH, MockNotification(Arc::clone(&shared)))
        .build()
        .await
        .unwrap();
    (connection, shared)
}

fn kind(answer: Result<Status, crate::error::PermissionsError>) -> ErrorKind {
    answer.unwrap_err().kind()
}

#[tokio::test]
async fn linux_portal_camera_is_checked_without_a_dialog_and_granted_by_one() {
    let daemon = Daemon::start();
    let (_service, shared) = portals(&daemon, Portals::default()).await;
    let backend = backend(daemon.flatpak());
    assert_eq!(backend.check(Permission::Camera).await, Ok(Status::Denied));
    assert!(state(&shared).log.is_empty(), "check never shows a dialog");
    assert_eq!(
        backend.request(Permission::Camera).await,
        Ok(Status::Granted)
    );
    assert_eq!(backend.check(Permission::Camera).await, Ok(Status::Granted));
    assert_eq!(state(&shared).log, ["AccessCamera"]);
}

#[tokio::test]
async fn linux_portal_camera_refusal_is_permanent() {
    let daemon = Daemon::start();
    let answer = Portals {
        camera_answer: 1,
        ..Portals::default()
    };
    let (_service, _shared) = portals(&daemon, answer).await;
    let backend = backend(daemon.flatpak());
    assert_eq!(
        backend.request(Permission::Camera).await,
        Ok(Status::PermanentlyDenied)
    );
}

#[tokio::test]
async fn linux_portal_camera_switched_off_is_service_disabled() {
    let daemon = Daemon::start();
    let locked = Portals {
        camera_locked: true,
        ..Portals::default()
    };
    let (_service, _shared) = portals(&daemon, locked).await;
    let backend = backend(daemon.flatpak());
    assert_eq!(
        kind(backend.check(Permission::Camera).await),
        ErrorKind::ServiceDisabled
    );
    assert_eq!(
        kind(backend.request(Permission::Camera).await),
        ErrorKind::ServiceDisabled
    );
}

#[tokio::test]
async fn linux_dropped_request_closes_the_portal_request() {
    let daemon = Daemon::start();
    let silent = Portals {
        silent: true,
        ..Portals::default()
    };
    let (_service, shared) = portals(&daemon, silent).await;
    let backend = backend(daemon.flatpak());
    let waited =
        tokio::time::timeout(Duration::from_secs(2), backend.request(Permission::Camera)).await;
    assert!(waited.is_err(), "nobody answered the dialog");
    for _ in 0..100 {
        if state(&shared)
            .log
            .iter()
            .any(|line| line == "request closed")
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the portal request stayed open: {:?}", state(&shared).log);
}

#[tokio::test]
async fn linux_portal_location_opens_a_session_and_closes_it() {
    let daemon = Daemon::start();
    let (_service, shared) = portals(&daemon, Portals::default()).await;
    let backend = backend(daemon.flatpak());
    assert_eq!(
        backend.check(Permission::Location).await,
        Ok(Status::Denied)
    );
    assert_eq!(
        backend.request(Permission::Location).await,
        Ok(Status::Granted)
    );
    assert_eq!(
        backend.check(Permission::Location).await,
        Ok(Status::Granted)
    );
    assert_eq!(state(&shared).log, ["CreateSession", "session closed"]);
}

#[tokio::test]
async fn linux_portal_location_answers_map_to_statuses() {
    let daemon = Daemon::start();
    let (_service, shared) = portals(&daemon, Portals::default()).await;
    let backend = backend(daemon.flatpak());
    state(&shared).location_answer = 1;
    assert_eq!(
        backend.request(Permission::Location).await,
        Ok(Status::PermanentlyDenied)
    );
    state(&shared).location_answer = 2;
    assert_eq!(
        kind(backend.request(Permission::Location).await),
        ErrorKind::ServiceDisabled
    );
}

#[tokio::test]
async fn linux_portal_background_location_needs_background_too() {
    let daemon = Daemon::start();
    let (_service, shared) = portals(&daemon, Portals::default()).await;
    let backend = backend(daemon.flatpak());
    assert_eq!(
        backend.request(Permission::LocationAlways).await,
        Ok(Status::PermanentlyDenied)
    );
    state(&shared).background = true;
    assert_eq!(
        backend.request(Permission::LocationAlways).await,
        Ok(Status::Granted)
    );
    assert!(
        state(&shared)
            .log
            .contains(&"RequestBackground autostart=false".to_owned())
    );
}

#[tokio::test]
async fn linux_portal_notification_refusal_is_permanent() {
    let daemon = Daemon::start();
    let (_service, shared) = portals(&daemon, Portals::default()).await;
    let backend = backend(daemon.flatpak());
    assert_eq!(
        backend.check(Permission::Notifications).await,
        Ok(Status::Granted)
    );
    state(&shared).notifications_refused = true;
    assert_eq!(
        backend.request(Permission::Notifications).await,
        Ok(Status::PermanentlyDenied)
    );
}

#[tokio::test]
async fn linux_portal_too_old_to_tell_never_grants_notifications() {
    let daemon = Daemon::start();
    let old = Portals {
        notifications_refused: true,
        old_notification_portal: true,
        ..Portals::default()
    };
    let (_service, _shared) = portals(&daemon, old).await;
    let backend = backend(daemon.flatpak());
    assert_eq!(
        kind(backend.check(Permission::Notifications).await),
        ErrorKind::Backend
    );
    assert_eq!(
        kind(backend.request(Permission::Notifications).await),
        ErrorKind::Backend
    );
}

#[tokio::test]
async fn linux_missing_portal_is_service_disabled() {
    let daemon = Daemon::start();
    let backend = backend(daemon.flatpak());
    for permission in [
        Permission::Camera,
        Permission::Location,
        Permission::Notifications,
    ] {
        assert_eq!(
            kind(backend.check(permission).await),
            ErrorKind::ServiceDisabled,
            "check {permission:?}"
        );
        assert_eq!(
            kind(backend.request(permission).await),
            ErrorKind::ServiceDisabled,
            "request {permission:?}"
        );
    }
}

#[tokio::test]
async fn linux_host_services_are_found_running_or_activatable() {
    let daemon = Daemon::start();
    let backend = backend(daemon.environment());
    for permission in [Permission::Notifications, Permission::Bluetooth] {
        assert_eq!(
            kind(backend.check(permission).await),
            ErrorKind::ServiceDisabled,
            "{permission:?}"
        );
    }
    let _bluez = Builder::address(daemon.address.as_str())
        .name("org.bluez")
        .build()
        .await
        .unwrap();
    assert_eq!(
        backend.check(Permission::Bluetooth).await,
        Ok(Status::Granted)
    );
    daemon.folder.file(
        "services/org.freedesktop.Notifications.service",
        "[D-BUS Service]\nName=org.freedesktop.Notifications\nExec=/bin/false\n",
        0o600,
    );
    let control = Builder::address(daemon.address.as_str())
        .build()
        .await
        .unwrap();
    control
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "ReloadConfig",
            &(),
        )
        .await
        .unwrap();
    assert_eq!(
        backend.request(Permission::Notifications).await,
        Ok(Status::Granted)
    );
}

struct MockGeoClue {
    delay: Duration,
    refusal: Arc<Mutex<Option<String>>>,
    log: Arc<Mutex<Vec<String>>>,
}

#[zbus::interface(name = "org.freedesktop.GeoClue2.Manager")]
impl MockGeoClue {
    async fn get_client(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let path = "/org/freedesktop/GeoClue2/Client/1";
        server
            .at(
                path,
                MockClient {
                    delay: self.delay,
                    refusal: Arc::clone(&self.refusal),
                    log: Arc::clone(&self.log),
                    desktop_id: String::new(),
                },
            )
            .await?;
        Ok(OwnedObjectPath::try_from(path).unwrap())
    }
}

struct MockClient {
    delay: Duration,
    refusal: Arc<Mutex<Option<String>>>,
    log: Arc<Mutex<Vec<String>>>,
    desktop_id: String,
}

#[zbus::interface(name = "org.freedesktop.GeoClue2.Client")]
impl MockClient {
    async fn start(&self) -> zbus::fdo::Result<()> {
        async_io::Timer::after(self.delay).await;
        if let Some(reason) = self.refusal.lock().unwrap().clone() {
            return Err(zbus::fdo::Error::AccessDenied(reason));
        }
        let line = format!("Start as {}", self.desktop_id);
        self.log.lock().unwrap().push(line);
        Ok(())
    }

    fn stop(&self) {
        self.log.lock().unwrap().push("Stop".to_owned());
    }

    #[zbus(property)]
    fn desktop_id(&self) -> String {
        self.desktop_id.clone()
    }

    #[zbus(property)]
    fn set_desktop_id(&mut self, id: String) {
        self.desktop_id = id;
    }
}

#[tokio::test]
async fn linux_host_location_is_what_geoclue_says() {
    let daemon = Daemon::start();
    let backend = backend(daemon.environment());
    assert_eq!(
        kind(backend.check(Permission::Location).await),
        ErrorKind::ServiceDisabled,
        "no GeoClue"
    );

    let refusal = Arc::new(Mutex::new(None));
    let log = Arc::new(Mutex::new(Vec::new()));
    let manager = MockGeoClue {
        delay: Duration::ZERO,
        refusal: Arc::clone(&refusal),
        log: Arc::clone(&log),
    };
    let _geoclue = Builder::address(daemon.address.as_str())
        .name("org.freedesktop.GeoClue2")
        .serve_at("/org/freedesktop/GeoClue2/Manager", manager)
        .build()
        .await
        .unwrap();
    assert_eq!(
        backend.request(Permission::Location).await,
        Ok(Status::Granted)
    );
    assert_eq!(*log.lock().unwrap(), ["Start as tests", "Stop"]);

    *refusal.lock().unwrap() = Some("'tests' disallowed by configuration for UID 1".to_owned());
    assert_eq!(
        backend.check(Permission::Location).await,
        Ok(Status::PermanentlyDenied)
    );
    *refusal.lock().unwrap() = Some("Geolocation disabled for UID 1".to_owned());
    assert_eq!(
        kind(backend.check(Permission::Location).await),
        ErrorKind::ServiceDisabled
    );
}

#[tokio::test]
async fn linux_host_location_outlasts_geoclues_wait_for_an_agent() {
    let daemon = Daemon::start();
    let manager = MockGeoClue {
        delay: Duration::from_millis(5500),
        refusal: Arc::new(Mutex::new(None)),
        log: Arc::new(Mutex::new(Vec::new())),
    };
    let _geoclue = Builder::address(daemon.address.as_str())
        .name("org.freedesktop.GeoClue2")
        .serve_at("/org/freedesktop/GeoClue2/Manager", manager)
        .build()
        .await
        .unwrap();
    assert_eq!(
        backend(daemon.environment())
            .request(Permission::Location)
            .await,
        Ok(Status::Granted)
    );
}

struct MockActions(Arc<Mutex<Vec<String>>>);

#[zbus::interface(name = "org.gtk.Actions")]
impl MockActions {
    fn activate(
        &self,
        action: String,
        parameter: Vec<OwnedVariant>,
        _platform_data: HashMap<String, OwnedVariant>,
    ) {
        self.0
            .lock()
            .unwrap()
            .push(format!("{action} {parameter:?}"));
    }
}

#[tokio::test]
async fn linux_settings_open_gnome_panels() {
    let daemon = Daemon::start();
    let mut environment = daemon.environment();
    environment.desktop = "ubuntu:GNOME".to_owned();
    let backend = backend(environment);
    assert_eq!(
        backend
            .open_settings(Permission::Camera)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::UnsupportedPlatform,
        "no GNOME Settings on the bus"
    );

    let log = Arc::new(Mutex::new(Vec::new()));
    let _settings = Builder::address(daemon.address.as_str())
        .name("org.gnome.Settings")
        .serve_at("/org/gnome/Settings", MockActions(Arc::clone(&log)))
        .build()
        .await
        .unwrap();
    assert_eq!(backend.open_settings(Permission::Camera).await, Ok(()));
    assert_eq!(backend.open_settings(Permission::Microphone).await, Ok(()));
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 2);
    for part in ["launch-panel", "privacy", "camera"] {
        assert!(log[0].contains(part), "{part}: {}", log[0]);
    }
    assert!(log[1].contains("sound"), "{}", log[1]);
}

fn script(folder: &Folder, name: &str, body: &str) -> PathBuf {
    let path = folder.0.join(name);
    // why: a program this process still holds open for writing can fail to start with ETXTBSY.
    let written = Command::new("sh")
        .args([
            "-c",
            "printf '#!/bin/sh\\n%s\\n' \"$1\" > \"$0\" && chmod 700 \"$0\"",
        ])
        .arg(&path)
        .arg(body)
        .status()
        .unwrap();
    assert!(written.success());
    path
}

async fn written(path: &Path) -> String {
    for _ in 0..100 {
        if let Ok(text) = fs::read_to_string(path)
            && text.ends_with('\n')
        {
            return text;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("nothing wrote {}", path.display());
}

#[tokio::test]
async fn linux_settings_open_kde_modules_and_refuse_elsewhere() {
    let daemon = Daemon::start();
    let opened = daemon.folder.0.join("opened");
    let mut environment = daemon.environment();
    environment.desktop = "KDE".to_owned();
    environment.system_settings = script(
        &daemon.folder,
        "systemsettings",
        &format!("echo \"$1\" > {}", opened.display()),
    );
    let kde = backend(environment);
    assert_eq!(kde.open_settings(Permission::Bluetooth).await, Ok(()));
    assert_eq!(written(&opened).await, "kcm_bluetooth\n");

    let unsupported = |answer: Result<(), crate::error::PermissionsError>| {
        assert_eq!(answer.unwrap_err().kind(), ErrorKind::UnsupportedPlatform);
    };
    unsupported(kde.open_settings(Permission::Camera).await);
    let mut environment = daemon.environment();
    environment.desktop = "KDE".to_owned();
    unsupported(
        backend(environment)
            .open_settings(Permission::Bluetooth)
            .await,
    );
    unsupported(
        backend(daemon.environment())
            .open_settings(Permission::Camera)
            .await,
    );
}

#[tokio::test]
async fn linux_snap_plugs_are_read_from_snapctl() {
    let daemon = Daemon::start();
    let mut environment = daemon.environment();
    environment.snap = true;
    environment.apparmor = vec![
        daemon
            .folder
            .file("label", "snap.app.app (enforce)\n", 0o600),
    ];
    environment.snapctl = script(
        &daemon.folder,
        "snapctl",
        "[ \"$1 $2\" = \"is-connected audio-record\" ]",
    );
    let backend = backend(environment);
    assert_eq!(
        backend.check(Permission::Microphone).await,
        Ok(Status::Granted)
    );
    assert_eq!(
        backend.check(Permission::Bluetooth).await,
        Ok(Status::PermanentlyDenied)
    );
}

#[tokio::test]
async fn linux_a_camera_the_user_cannot_open_is_denied() {
    let daemon = Daemon::start();
    let mut environment = daemon.environment();
    environment.devices = daemon.folder.0.join("dev");
    fs::create_dir_all(&environment.devices).unwrap();
    let backend = backend(environment);
    assert_eq!(
        backend.check(Permission::Camera).await,
        Ok(Status::Granted),
        "no camera, nothing refused"
    );
    daemon.folder.file("dev/video0", "", 0o000);
    assert_eq!(
        backend.check(Permission::Camera).await,
        Ok(Status::PermanentlyDenied),
        "run these tests as a normal user, not root"
    );
    daemon.folder.file("dev/video1", "", 0o600);
    assert_eq!(backend.check(Permission::Camera).await, Ok(Status::Granted));
}
