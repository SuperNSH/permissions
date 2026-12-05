#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Granted,
    Denied,
    PermanentlyDenied,
    Limited,
    Restricted,
}

pub fn status_wire_name(status: Status) -> &'static str {
    match status {
        Status::Granted => "granted",
        Status::Denied => "denied",
        Status::PermanentlyDenied => "permanentlyDenied",
        Status::Limited => "limited",
        Status::Restricted => "restricted",
    }
}

pub fn status_from_wire(name: &str) -> Option<Status> {
    match name {
        "granted" => Some(Status::Granted),
        "denied" => Some(Status::Denied),
        "permanentlyDenied" => Some(Status::PermanentlyDenied),
        "limited" => Some(Status::Limited),
        "restricted" => Some(Status::Restricted),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY_STATUS: [Status; 5] = [
        Status::Granted,
        Status::Denied,
        Status::PermanentlyDenied,
        Status::Limited,
        Status::Restricted,
    ];

    #[test]
    fn status_wire_names_round_trip() {
        let names: Vec<&str> = EVERY_STATUS.map(status_wire_name).into_iter().collect();
        assert_eq!(
            names,
            [
                "granted",
                "denied",
                "permanentlyDenied",
                "limited",
                "restricted"
            ]
        );
        for status in EVERY_STATUS {
            assert_eq!(status_from_wire(status_wire_name(status)), Some(status));
        }
        assert_eq!(status_from_wire("Granted"), None);
        assert_eq!(status_from_wire(""), None);
    }
}
