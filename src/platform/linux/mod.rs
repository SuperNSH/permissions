#[cfg(target_os = "linux")]
mod native;
#[cfg(all(test, target_os = "linux"))]
mod native_tests;
mod sandbox;

#[cfg(not(target_os = "linux"))]
use std::future::ready;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::{
    backend::{BackendFuture, PermissionBackend},
    error::{ErrorKind, PermissionsError},
    permission::Permission,
    status::Status,
};

use sandbox::{Flatpak, Sandbox};

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const BLUEZ: &str = "org.bluez";
const SENSORS: &str = "net.hadess.SensorProxy";
const CALENDAR_SERVICES: [&str; 2] = [
    "org.gnome.evolution.dataserver.Calendar",
    "org.freedesktop.Akonadi",
];
const CONTACT_SERVICES: [&str; 2] = [
    "org.gnome.evolution.dataserver.AddressBook",
    "org.freedesktop.Akonadi",
];

type Answer<'a, T> = BackendFuture<'a, Result<T, PermissionsError>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bus {
    Session,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "linux", test)), expect(dead_code))]
enum Portal {
    Allowed,
    Refused,
    SwitchedOff,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "linux", test)), expect(dead_code))]
enum LocationService {
    Ready,
    Off,
    Forbidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Panel {
    Camera,
    Sound,
    Location,
    Notifications,
    Bluetooth,
}

trait LinuxRaw: Send + Sync {
    fn sandbox(&self) -> Result<Sandbox, PermissionsError>;

    fn camera_blocked(&self) -> Result<bool, PermissionsError>;

    fn has_service(&self, bus: Bus, name: &'static str) -> Answer<'_, bool>;

    fn location_service(&self) -> Answer<'_, LocationService>;

    fn camera_state(&self) -> Answer<'_, Portal>;

    fn ask_camera(&self) -> Answer<'_, Portal>;

    fn has_location_portal(&self, background: bool) -> Answer<'_, bool>;

    fn ask_location(&self) -> Answer<'_, Portal>;

    fn ask_background(&self) -> Answer<'_, Portal>;

    fn notification_state(&self) -> Answer<'_, Portal>;

    fn snap_connected(&self, plug: &'static str) -> Answer<'_, bool>;

    fn open_panel(&self, panel: Panel) -> Answer<'_, ()>;
}

#[derive(Default)]
struct Grants {
    location: bool,
    location_always: bool,
}

struct LinuxBridge<R: LinuxRaw> {
    raw: R,
    grants: Mutex<Grants>,
}

fn declared(allowed: bool) -> Status {
    if allowed {
        Status::Granted
    } else {
        Status::PermanentlyDenied
    }
}

fn whole_or_chosen(whole: bool) -> Status {
    if whole {
        Status::Granted
    } else {
        Status::Limited
    }
}

fn failure(kind: ErrorKind) -> PermissionsError {
    PermissionsError::new(kind)
}

impl<R: LinuxRaw> LinuxBridge<R> {
    fn new(raw: R) -> Self {
        Self {
            raw,
            grants: Mutex::new(Grants::default()),
        }
    }

    fn grants(&self) -> MutexGuard<'_, Grants> {
        self.grants.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn resolve(&self, kind: Permission, ask: bool) -> Result<Status, PermissionsError> {
        let sandbox = self.raw.sandbox()?;
        match kind {
            Permission::Camera => self.camera(&sandbox, ask).await,
            Permission::Microphone | Permission::Speech => match &sandbox {
                Sandbox::Host => Ok(Status::Granted),
                Sandbox::Flatpak(flatpak) => Ok(declared(flatpak.audio())),
                Sandbox::Snap => Ok(declared(self.raw.snap_connected("audio-record").await?)),
            },
            Permission::Photos => {
                self.files(&sandbox, |flatpak| flatpak.reads("xdg-pictures"))
                    .await
            }
            Permission::PhotosAddOnly => {
                self.files(&sandbox, |flatpak| flatpak.writes("xdg-pictures"))
                    .await
            }
            Permission::MediaLibrary => {
                self.files(&sandbox, |flatpak| {
                    flatpak.reads("xdg-music") && flatpak.reads("xdg-videos")
                })
                .await
            }
            Permission::Location | Permission::LocationAlways | Permission::LocationWhenInUse => {
                let always = kind == Permission::LocationAlways;
                match sandbox {
                    Sandbox::Host => match self.raw.location_service().await? {
                        LocationService::Ready => Ok(Status::Granted),
                        LocationService::Off => Err(failure(ErrorKind::ServiceDisabled)),
                        LocationService::Forbidden => Ok(Status::PermanentlyDenied),
                    },
                    Sandbox::Flatpak(_) | Sandbox::Snap if ask => {
                        self.ask_sandboxed_location(always).await
                    }
                    Sandbox::Flatpak(_) | Sandbox::Snap => {
                        self.check_sandboxed_location(always).await
                    }
                }
            }
            Permission::Notifications => self.notifications(&sandbox).await,
            Permission::Bluetooth => self.bluetooth(&sandbox).await,
            Permission::Calendar | Permission::Reminders => {
                self.data_service(&sandbox, CALENDAR_SERVICES, "calendar-service")
                    .await
            }
            Permission::Contacts => {
                self.data_service(&sandbox, CONTACT_SERVICES, "contacts-service")
                    .await
            }
            Permission::Motion => match &sandbox {
                Sandbox::Host => Ok(Status::Granted),
                Sandbox::Flatpak(flatpak) => Ok(declared(
                    flatpak.all_devices() || flatpak.talks_on_system(SENSORS),
                )),
                Sandbox::Snap => Ok(declared(self.raw.snap_connected("iio").await?)),
            },
            Permission::AppTrackingTransparency => Ok(Status::Granted),
        }
    }

    async fn camera(&self, sandbox: &Sandbox, ask: bool) -> Result<Status, PermissionsError> {
        match sandbox {
            Sandbox::Host => return Ok(declared(!self.raw.camera_blocked()?)),
            Sandbox::Flatpak(flatpak) if flatpak.all_devices() => return Ok(Status::Granted),
            Sandbox::Snap if self.raw.snap_connected("camera").await? => {
                return Ok(Status::Granted);
            }
            Sandbox::Flatpak(_) | Sandbox::Snap => {}
        }
        let mut answer = self.raw.camera_state().await?;
        if answer == Portal::Refused {
            if !ask {
                return Ok(Status::Denied);
            }
            answer = self.raw.ask_camera().await?;
        }
        match answer {
            Portal::Allowed => Ok(Status::Granted),
            Portal::Refused => Ok(Status::PermanentlyDenied),
            Portal::SwitchedOff => Err(failure(ErrorKind::ServiceDisabled)),
            Portal::Failed => Err(failure(ErrorKind::Backend)),
        }
    }

    async fn files(
        &self,
        sandbox: &Sandbox,
        granted: impl FnOnce(&Flatpak) -> bool,
    ) -> Result<Status, PermissionsError> {
        match sandbox {
            Sandbox::Host => Ok(Status::Granted),
            Sandbox::Flatpak(flatpak) => Ok(whole_or_chosen(granted(flatpak))),
            Sandbox::Snap => Ok(whole_or_chosen(self.raw.snap_connected("home").await?)),
        }
    }

    async fn check_sandboxed_location(&self, always: bool) -> Result<Status, PermissionsError> {
        let granted = {
            let grants = self.grants();
            if always {
                grants.location_always
            } else {
                grants.location
            }
        };
        if granted {
            Ok(Status::Granted)
        } else if self.raw.has_location_portal(always).await? {
            Ok(Status::Denied)
        } else {
            Err(failure(ErrorKind::ServiceDisabled))
        }
    }

    async fn ask_sandboxed_location(&self, always: bool) -> Result<Status, PermissionsError> {
        match self.raw.ask_location().await? {
            Portal::Allowed => self.grants().location = true,
            Portal::Refused => {
                *self.grants() = Grants::default();
                return Ok(Status::PermanentlyDenied);
            }
            Portal::SwitchedOff | Portal::Failed => {
                return Err(failure(ErrorKind::ServiceDisabled));
            }
        }
        if !always {
            return Ok(Status::Granted);
        }
        let answer = self.raw.ask_background().await?;
        self.grants().location_always = answer == Portal::Allowed;
        match answer {
            Portal::Allowed => Ok(Status::Granted),
            Portal::Refused => Ok(Status::PermanentlyDenied),
            Portal::SwitchedOff => Err(failure(ErrorKind::ServiceDisabled)),
            Portal::Failed => Err(failure(ErrorKind::Backend)),
        }
    }

    async fn notifications(&self, sandbox: &Sandbox) -> Result<Status, PermissionsError> {
        let direct = match sandbox {
            Sandbox::Host => true,
            Sandbox::Flatpak(flatpak) => flatpak.talks_on_session(NOTIFICATIONS),
            Sandbox::Snap => false,
        };
        if direct {
            return self.running(Bus::Session, NOTIFICATIONS).await;
        }
        match self.raw.notification_state().await? {
            Portal::Allowed => Ok(Status::Granted),
            Portal::Refused => Ok(Status::PermanentlyDenied),
            Portal::SwitchedOff => Err(failure(ErrorKind::ServiceDisabled)),
            Portal::Failed => Err(failure(ErrorKind::Backend)),
        }
    }

    async fn bluetooth(&self, sandbox: &Sandbox) -> Result<Status, PermissionsError> {
        match sandbox {
            Sandbox::Host => self.running(Bus::System, BLUEZ).await,
            Sandbox::Flatpak(flatpak) if flatpak.talks_on_system(BLUEZ) => {
                self.running(Bus::System, BLUEZ).await
            }
            Sandbox::Flatpak(flatpak) => Ok(declared(flatpak.bluetooth_sockets())),
            Sandbox::Snap => Ok(declared(self.raw.snap_connected("bluez").await?)),
        }
    }

    async fn running(&self, bus: Bus, name: &'static str) -> Result<Status, PermissionsError> {
        if self.raw.has_service(bus, name).await? {
            Ok(Status::Granted)
        } else {
            Err(failure(ErrorKind::ServiceDisabled))
        }
    }

    async fn data_service(
        &self,
        sandbox: &Sandbox,
        services: [&str; 2],
        plug: &'static str,
    ) -> Result<Status, PermissionsError> {
        match sandbox {
            Sandbox::Host => Ok(Status::Granted),
            Sandbox::Flatpak(flatpak) => Ok(declared(
                services
                    .iter()
                    .any(|service| flatpak.talks_on_session(service)),
            )),
            Sandbox::Snap => Ok(declared(self.raw.snap_connected(plug).await?)),
        }
    }

    async fn settings(&self, kind: Permission) -> Result<(), PermissionsError> {
        let panel = match kind {
            Permission::Camera => Panel::Camera,
            Permission::Microphone | Permission::Speech => Panel::Sound,
            Permission::Location | Permission::LocationAlways | Permission::LocationWhenInUse => {
                Panel::Location
            }
            Permission::Notifications => Panel::Notifications,
            Permission::Bluetooth => Panel::Bluetooth,
            Permission::Photos
            | Permission::PhotosAddOnly
            | Permission::Calendar
            | Permission::Contacts
            | Permission::Reminders
            | Permission::Motion
            | Permission::MediaLibrary
            | Permission::AppTrackingTransparency => {
                return Err(failure(ErrorKind::UnsupportedPlatform));
            }
        };
        self.raw.open_panel(panel).await
    }
}

impl<R: LinuxRaw> PermissionBackend for LinuxBridge<R> {
    fn check(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        Box::pin(self.resolve(kind, false))
    }

    fn request(&self, kind: Permission) -> BackendFuture<'_, Result<Status, PermissionsError>> {
        Box::pin(self.resolve(kind, true))
    }

    fn open_settings(&self, kind: Permission) -> BackendFuture<'_, Result<(), PermissionsError>> {
        Box::pin(self.settings(kind))
    }
}

#[cfg(not(target_os = "linux"))]
struct HostRaw;

#[cfg(not(target_os = "linux"))]
fn unavailable<T: 'static>() -> Answer<'static, T> {
    Box::pin(ready(Err(failure(ErrorKind::BridgeUnavailable))))
}

#[cfg(not(target_os = "linux"))]
impl LinuxRaw for HostRaw {
    fn sandbox(&self) -> Result<Sandbox, PermissionsError> {
        Err(failure(ErrorKind::BridgeUnavailable))
    }

    fn camera_blocked(&self) -> Result<bool, PermissionsError> {
        Err(failure(ErrorKind::BridgeUnavailable))
    }

    fn has_service(&self, _bus: Bus, _name: &'static str) -> Answer<'_, bool> {
        unavailable()
    }

    fn location_service(&self) -> Answer<'_, LocationService> {
        unavailable()
    }

    fn camera_state(&self) -> Answer<'_, Portal> {
        unavailable()
    }

    fn ask_camera(&self) -> Answer<'_, Portal> {
        unavailable()
    }

    fn has_location_portal(&self, _background: bool) -> Answer<'_, bool> {
        unavailable()
    }

    fn ask_location(&self) -> Answer<'_, Portal> {
        unavailable()
    }

    fn ask_background(&self) -> Answer<'_, Portal> {
        unavailable()
    }

    fn notification_state(&self) -> Answer<'_, Portal> {
        unavailable()
    }

    fn snap_connected(&self, _plug: &'static str) -> Answer<'_, bool> {
        unavailable()
    }

    fn open_panel(&self, _panel: Panel) -> Answer<'_, ()> {
        unavailable()
    }
}

pub fn default_backend() -> Arc<dyn PermissionBackend> {
    #[cfg(target_os = "linux")]
    {
        Arc::new(LinuxBridge::new(native::NativeLinux::from_environment()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Arc::new(LinuxBridge::new(HostRaw))
    }
}

#[cfg(test)]
mod tests;
