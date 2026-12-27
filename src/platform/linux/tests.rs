use std::future::ready;

use super::*;

const EVERY_KIND: [Permission; 16] = [
    Permission::Camera,
    Permission::Microphone,
    Permission::Photos,
    Permission::PhotosAddOnly,
    Permission::Location,
    Permission::LocationAlways,
    Permission::LocationWhenInUse,
    Permission::Notifications,
    Permission::Bluetooth,
    Permission::Speech,
    Permission::Calendar,
    Permission::Contacts,
    Permission::Reminders,
    Permission::Motion,
    Permission::MediaLibrary,
    Permission::AppTrackingTransparency,
];

struct Script {
    sandbox: Sandbox,
    camera_blocked: bool,
    service: bool,
    location: LocationService,
    camera: Portal,
    camera_asked: Portal,
    portal: bool,
    location_asked: Portal,
    background: Portal,
    notifications: Portal,
    plugs: &'static [&'static str],
    calls: Mutex<Vec<String>>,
}

impl Script {
    fn new(sandbox: Sandbox) -> Self {
        Self {
            sandbox,
            camera_blocked: false,
            service: true,
            location: LocationService::Ready,
            camera: Portal::Refused,
            camera_asked: Portal::Allowed,
            portal: true,
            location_asked: Portal::Allowed,
            background: Portal::Allowed,
            notifications: Portal::Allowed,
            plugs: &[],
            calls: Mutex::new(Vec::new()),
        }
    }

    fn log<T: Send + 'static>(&self, call: impl Into<String>, value: T) -> Answer<'static, T> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call.into());
        Box::pin(ready(Ok(value)))
    }
}

impl LinuxRaw for Script {
    fn sandbox(&self) -> Result<Sandbox, PermissionsError> {
        Ok(self.sandbox.clone())
    }

    fn camera_blocked(&self) -> Result<bool, PermissionsError> {
        Ok(self.camera_blocked)
    }

    fn has_service(&self, bus: Bus, name: &'static str) -> Answer<'_, bool> {
        self.log(format!("{bus:?} {name}"), self.service)
    }

    fn location_service(&self) -> Answer<'_, LocationService> {
        self.log("geoclue", self.location)
    }

    fn camera_state(&self) -> Answer<'_, Portal> {
        self.log("camera state", self.camera)
    }

    fn ask_camera(&self) -> Answer<'_, Portal> {
        self.log("camera dialog", self.camera_asked)
    }

    fn has_location_portal(&self, background: bool) -> Answer<'_, bool> {
        self.log(format!("location portal {background}"), self.portal)
    }

    fn ask_location(&self) -> Answer<'_, Portal> {
        self.log("location dialog", self.location_asked)
    }

    fn ask_background(&self) -> Answer<'_, Portal> {
        self.log("background dialog", self.background)
    }

    fn notification_state(&self) -> Answer<'_, Portal> {
        self.log("notification portal", self.notifications)
    }

    fn snap_connected(&self, plug: &'static str) -> Answer<'_, bool> {
        self.log(format!("plug {plug}"), self.plugs.contains(&plug))
    }

    fn open_panel(&self, panel: Panel) -> Answer<'_, ()> {
        self.log(format!("panel {panel:?}"), ())
    }
}

fn bridge(sandbox: Sandbox, change: impl FnOnce(&mut Script)) -> LinuxBridge<Script> {
    let mut script = Script::new(sandbox);
    change(&mut script);
    LinuxBridge::new(script)
}

fn calls(bridge: &LinuxBridge<Script>) -> Vec<String> {
    bridge
        .raw
        .calls
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn flatpak(context: &str) -> Sandbox {
    Sandbox::Flatpak(Flatpak::parse(context))
}

async fn statuses(bridge: &LinuxBridge<Script>) -> Vec<(Permission, Status)> {
    let mut statuses = Vec::new();
    for kind in EVERY_KIND {
        statuses.push((kind, bridge.check(kind).await.unwrap()));
    }
    statuses
}

#[tokio::test]
async fn linux_ordinary_apps_are_granted_what_has_no_permission_step() {
    let bridge = bridge(Sandbox::Host, |_| {});
    for (kind, status) in statuses(&bridge).await {
        assert_eq!(status, Status::Granted, "{kind:?}");
    }
    for kind in EVERY_KIND {
        assert_eq!(bridge.request(kind).await, Ok(Status::Granted), "{kind:?}");
    }
    assert!(
        !calls(&bridge).iter().any(|call| call.ends_with("dialog")),
        "an ordinary app is never shown a dialog"
    );
}

#[tokio::test]
async fn linux_ordinary_apps_report_what_really_blocks_them() {
    let bridge = bridge(Sandbox::Host, |script| {
        script.camera_blocked = true;
        script.service = false;
        script.location = LocationService::Forbidden;
    });
    for kind in [Permission::Camera, Permission::LocationAlways] {
        assert_eq!(
            bridge.check(kind).await,
            Ok(Status::PermanentlyDenied),
            "{kind:?}"
        );
    }
    for kind in [Permission::Notifications, Permission::Bluetooth] {
        assert_eq!(
            bridge.request(kind).await.unwrap_err().kind(),
            ErrorKind::ServiceDisabled,
            "{kind:?}"
        );
    }
    assert!(calls(&bridge).contains(&"Session org.freedesktop.Notifications".to_owned()));
    assert!(calls(&bridge).contains(&"System org.bluez".to_owned()));
}

#[tokio::test]
async fn linux_location_off_is_service_disabled() {
    let bridge = bridge(Sandbox::Host, |script| {
        script.location = LocationService::Off
    });
    assert_eq!(
        bridge.check(Permission::Location).await.unwrap_err().kind(),
        ErrorKind::ServiceDisabled
    );
}

#[tokio::test]
async fn linux_an_empty_flatpak_gets_only_what_it_declares() {
    let bridge = bridge(flatpak(""), |script| script.portal = false);
    for kind in [
        Permission::Microphone,
        Permission::Speech,
        Permission::Bluetooth,
        Permission::Calendar,
        Permission::Contacts,
        Permission::Reminders,
        Permission::Motion,
    ] {
        assert_eq!(
            bridge.check(kind).await,
            Ok(Status::PermanentlyDenied),
            "{kind:?}"
        );
        assert_eq!(
            bridge.request(kind).await,
            Ok(Status::PermanentlyDenied),
            "{kind:?}"
        );
    }
    for kind in [
        Permission::Photos,
        Permission::PhotosAddOnly,
        Permission::MediaLibrary,
    ] {
        assert_eq!(bridge.check(kind).await, Ok(Status::Limited), "{kind:?}");
    }
    assert_eq!(
        bridge.check(Permission::AppTrackingTransparency).await,
        Ok(Status::Granted)
    );
}

#[tokio::test]
async fn linux_a_flatpak_with_holes_is_granted_through_them() {
    let info = "[Context]
sockets=pulseaudio;
devices=all;
features=bluetooth;
filesystems=host;
[Session Bus Policy]
org.gnome.evolution.dataserver.*=talk
org.freedesktop.Notifications=talk
";
    let bridge = bridge(flatpak(info), |script| script.portal = false);
    for kind in [
        Permission::Camera,
        Permission::Microphone,
        Permission::Photos,
        Permission::PhotosAddOnly,
        Permission::MediaLibrary,
        Permission::Bluetooth,
        Permission::Calendar,
        Permission::Contacts,
        Permission::Reminders,
        Permission::Motion,
        Permission::Notifications,
    ] {
        assert_eq!(bridge.check(kind).await, Ok(Status::Granted), "{kind:?}");
    }
    assert_eq!(calls(&bridge), ["Session org.freedesktop.Notifications"]);
}

#[tokio::test]
async fn linux_the_camera_portal_is_asked_only_on_request() {
    let allowed = bridge(flatpak(""), |_| {});
    assert_eq!(allowed.check(Permission::Camera).await, Ok(Status::Denied));
    assert_eq!(calls(&allowed), ["camera state"]);
    assert_eq!(
        allowed.request(Permission::Camera).await,
        Ok(Status::Granted)
    );
    assert_eq!(calls(&allowed)[2], "camera dialog");

    for (asked, expected) in [
        (Portal::Refused, Ok(Status::PermanentlyDenied)),
        (Portal::SwitchedOff, Err(ErrorKind::ServiceDisabled)),
        (Portal::Failed, Err(ErrorKind::Backend)),
    ] {
        let refused = bridge(flatpak(""), |script| script.camera_asked = asked);
        let answer = refused.request(Permission::Camera).await;
        assert_eq!(answer.map_err(|error| error.kind()), expected, "{asked:?}");
    }
}

#[tokio::test]
async fn linux_sandboxed_location_is_remembered_once_granted() {
    let bridge = bridge(flatpak(""), |_| {});
    assert_eq!(
        bridge.check(Permission::Location).await,
        Ok(Status::Denied),
        "the portal has no way to read the answer"
    );
    assert_eq!(
        bridge.request(Permission::Location).await,
        Ok(Status::Granted)
    );
    assert_eq!(
        bridge.check(Permission::LocationWhenInUse).await,
        Ok(Status::Granted)
    );
    assert_eq!(
        bridge.check(Permission::LocationAlways).await,
        Ok(Status::Denied)
    );
    assert_eq!(
        calls(&bridge),
        [
            "location portal false",
            "location dialog",
            "location portal true"
        ]
    );
}

#[tokio::test]
async fn linux_background_location_needs_location_and_background() {
    for (background, expected) in [
        (Portal::Allowed, Status::Granted),
        (Portal::Refused, Status::PermanentlyDenied),
    ] {
        let bridge = bridge(flatpak(""), |script| script.background = background);
        assert_eq!(
            bridge.request(Permission::LocationAlways).await,
            Ok(expected)
        );
        assert_eq!(calls(&bridge), ["location dialog", "background dialog"]);
    }

    let refused = bridge(flatpak(""), |script| {
        script.location_asked = Portal::Refused
    });
    assert_eq!(
        refused.request(Permission::LocationAlways).await,
        Ok(Status::PermanentlyDenied)
    );
    assert_eq!(calls(&refused), ["location dialog"]);
}

#[tokio::test]
async fn linux_a_missing_location_portal_is_service_disabled() {
    let bridge = bridge(flatpak(""), |script| {
        script.portal = false;
        script.location_asked = Portal::SwitchedOff;
    });
    for answer in [
        bridge.check(Permission::Location).await,
        bridge.request(Permission::Location).await,
    ] {
        assert_eq!(answer.unwrap_err().kind(), ErrorKind::ServiceDisabled);
    }
}

#[tokio::test]
async fn linux_snap_plugs_decide_what_a_snap_may_use() {
    let connected = bridge(Sandbox::Snap, |script| {
        script.plugs = &[
            "camera",
            "audio-record",
            "home",
            "bluez",
            "calendar-service",
            "contacts-service",
            "iio",
        ];
    });
    for kind in EVERY_KIND {
        if !matches!(
            kind,
            Permission::Location | Permission::LocationAlways | Permission::LocationWhenInUse
        ) {
            assert_eq!(connected.check(kind).await, Ok(Status::Granted), "{kind:?}");
        }
    }

    let bare = bridge(Sandbox::Snap, |script| {
        script.notifications = Portal::Refused;
    });
    for kind in [
        Permission::Camera,
        Permission::Photos,
        Permission::Notifications,
    ] {
        assert_eq!(
            bare.request(kind).await,
            Ok(match kind {
                Permission::Camera => Status::Granted,
                Permission::Photos => Status::Limited,
                _ => Status::PermanentlyDenied,
            }),
            "{kind:?}"
        );
    }
    for kind in [
        Permission::Microphone,
        Permission::Bluetooth,
        Permission::Calendar,
        Permission::Contacts,
        Permission::Motion,
    ] {
        assert_eq!(
            bare.check(kind).await,
            Ok(Status::PermanentlyDenied),
            "{kind:?}"
        );
    }
}

#[tokio::test]
async fn linux_settings_open_the_matching_panel_or_refuse() {
    let bridge = bridge(Sandbox::Host, |_| {});
    for kind in EVERY_KIND {
        let opened = bridge.open_settings(kind).await;
        match kind {
            Permission::Camera
            | Permission::Microphone
            | Permission::Speech
            | Permission::Location
            | Permission::LocationAlways
            | Permission::LocationWhenInUse
            | Permission::Notifications
            | Permission::Bluetooth => assert_eq!(opened, Ok(()), "{kind:?}"),
            _ => assert_eq!(
                opened.unwrap_err().kind(),
                ErrorKind::UnsupportedPlatform,
                "{kind:?}"
            ),
        }
    }
    assert_eq!(calls(&bridge).len(), 8);
}

#[cfg(not(target_os = "linux"))]
#[tokio::test]
async fn linux_off_linux_reports_the_missing_host_bridge() {
    let backend = default_backend();
    for kind in EVERY_KIND {
        assert_eq!(
            backend.check(kind).await.unwrap_err().kind(),
            ErrorKind::BridgeUnavailable
        );
    }
}
