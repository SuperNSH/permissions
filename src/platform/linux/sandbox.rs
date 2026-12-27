#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "linux", test)), expect(dead_code))]
pub(super) enum Sandbox {
    Host,
    Flatpak(Flatpak),
    Snap,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Flatpak {
    sockets: Vec<String>,
    devices: Vec<String>,
    features: Vec<String>,
    filesystems: Vec<String>,
    session: Vec<(String, String)>,
    system: Vec<(String, String)>,
}

impl Flatpak {
    #[cfg(any(target_os = "linux", test))]
    pub(super) fn parse(info: &str) -> Self {
        let mut flatpak = Self::default();
        let mut group = "";
        for line in info.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                group = name;
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let list = || {
                value
                    .split(';')
                    .filter(|item| !item.is_empty())
                    .map(str::to_owned)
                    .collect()
            };
            match (group, key) {
                ("Context", "sockets") => flatpak.sockets = list(),
                ("Context", "devices") => flatpak.devices = list(),
                ("Context", "features") => flatpak.features = list(),
                ("Context", "filesystems") => flatpak.filesystems = list(),
                ("Session Bus Policy", name) => {
                    flatpak.session.push((name.to_owned(), value.to_owned()));
                }
                ("System Bus Policy", name) => {
                    flatpak.system.push((name.to_owned(), value.to_owned()));
                }
                _ => {}
            }
        }
        flatpak
    }

    pub(super) fn all_devices(&self) -> bool {
        self.devices.iter().any(|device| device == "all")
    }

    pub(super) fn audio(&self) -> bool {
        self.all_devices()
            || self.sockets.iter().any(|socket| socket == "pulseaudio")
            || self
                .filesystems
                .iter()
                .any(|entry| without_mode(entry) == "xdg-run/pipewire-0")
    }

    pub(super) fn reads(&self, directory: &str) -> bool {
        self.filesystem(directory).is_some()
    }

    pub(super) fn writes(&self, directory: &str) -> bool {
        self.filesystem(directory)
            .is_some_and(|entry| !entry.ends_with(":ro"))
    }

    fn filesystem(&self, directory: &str) -> Option<&str> {
        let denied = |name: &str| {
            self.filesystems
                .iter()
                .any(|entry| entry.strip_prefix('!').map(without_mode) == Some(name))
        };
        if denied(directory) {
            return None;
        }
        [directory, "home", "~", "host"]
            .into_iter()
            .filter(|name| !denied(name))
            .flat_map(|name| {
                self.filesystems
                    .iter()
                    .filter(move |entry| without_mode(entry) == name)
            })
            .map(String::as_str)
            .max_by_key(|entry| !entry.ends_with(":ro"))
    }

    pub(super) fn bluetooth_sockets(&self) -> bool {
        self.features.iter().any(|feature| feature == "bluetooth")
    }

    pub(super) fn talks_on_session(&self, prefix: &str) -> bool {
        self.sockets.iter().any(|socket| socket == "session-bus") || talks(&self.session, prefix)
    }

    pub(super) fn talks_on_system(&self, prefix: &str) -> bool {
        self.sockets.iter().any(|socket| socket == "system-bus") || talks(&self.system, prefix)
    }
}

fn without_mode(entry: &str) -> &str {
    entry.split_once(':').map_or(entry, |(path, _)| path)
}

fn talks(policy: &[(String, String)], service: &str) -> bool {
    let versioned = |name: &str| {
        name.strip_prefix(service)
            .is_some_and(|version| version.bytes().all(|byte| byte.is_ascii_digit()))
    };
    policy
        .iter()
        .filter(|(_, access)| access == "talk" || access == "own")
        .any(|(name, _)| match name.strip_suffix(".*") {
            Some(parent) => {
                versioned(parent)
                    || service
                        .strip_prefix(parent)
                        .is_some_and(|rest| rest.starts_with('.'))
            }
            None => versioned(name),
        })
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn snap_confined(apparmor_label: &str) -> bool {
    let label = apparmor_label.trim_end_matches(['\0', '\n']);
    label.starts_with("snap.") && label.ends_with("(enforce)")
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = "[Application]
name=com.example.App
[Context]
shared=network;ipc;
sockets=wayland;pulseaudio;
devices=dri;
features=bluetooth;
filesystems=xdg-pictures:ro;xdg-music;!xdg-videos;home;
[Session Bus Policy]
org.gnome.evolution.dataserver.*=talk
org.freedesktop.Notifications=see
[System Bus Policy]
org.bluez=talk
";

    #[test]
    fn linux_flatpak_info_is_read() {
        let flatpak = Flatpak::parse(INFO);
        assert!(flatpak.audio());
        assert!(!flatpak.all_devices());
        assert!(flatpak.bluetooth_sockets());
        assert!(flatpak.talks_on_system("org.bluez"));
        assert!(!flatpak.talks_on_system("net.hadess.SensorProxy"));
        assert!(flatpak.talks_on_session("org.gnome.evolution.dataserver.Calendar"));
        assert!(flatpak.talks_on_session("org.gnome.evolution.dataserver.AddressBook"));
        assert!(
            !flatpak.talks_on_session("org.freedesktop.Notifications"),
            "see is not talk"
        );
    }

    #[test]
    fn linux_flatpak_bus_policy_matches_versioned_names_and_wildcards() {
        let flatpak = Flatpak::parse(
            "[Session Bus Policy]\norg.gnome.evolution.dataserver.Calendar8=talk\norg.gnomex.*=own\n",
        );
        assert!(flatpak.talks_on_session("org.gnome.evolution.dataserver.Calendar"));
        assert!(!flatpak.talks_on_session("org.gnome.evolution.dataserver.AddressBook"));
        assert!(!flatpak.talks_on_session("org.gnome"));
        assert!(Flatpak::parse("[Context]\nsockets=session-bus;\n").talks_on_session("any.name"));
    }

    #[test]
    fn linux_flatpak_filesystem_grants() {
        let flatpak = Flatpak::parse(INFO);
        assert!(flatpak.reads("xdg-pictures"));
        assert!(flatpak.writes("xdg-pictures"), "home is writable");
        assert!(flatpak.writes("xdg-music"));
        assert!(
            !flatpak.reads("xdg-videos"),
            "a negated folder stays closed"
        );

        let read_only = Flatpak::parse("[Context]\nfilesystems=xdg-pictures:ro;\n");
        assert!(read_only.reads("xdg-pictures"));
        assert!(!read_only.writes("xdg-pictures"));
        assert!(!read_only.reads("xdg-music"));

        let subfolder = Flatpak::parse("[Context]\nfilesystems=xdg-pictures/app;\n");
        assert!(!subfolder.reads("xdg-pictures"));

        let host = Flatpak::parse("[Context]\nfilesystems=host;\n");
        assert!(host.writes("xdg-videos"));
    }

    #[test]
    fn linux_flatpak_audio_needs_a_sound_socket_or_every_device() {
        assert!(!Flatpak::parse("[Context]\nsockets=wayland;\ndevices=dri;\n").audio());
        assert!(Flatpak::parse("[Context]\ndevices=all;\n").audio());
        assert!(Flatpak::parse("[Context]\nfilesystems=xdg-run/pipewire-0;\n").audio());
    }

    #[test]
    fn linux_only_an_enforced_snap_label_is_confined() {
        assert!(snap_confined("snap.app.app (enforce)\n"));
        assert!(!snap_confined("snap.app.app (complain)\n"));
        assert!(!snap_confined("unconfined\n"));
        assert!(!snap_confined("/usr/bin/code (enforce)\n"));
    }
}
