//! Versions, and what GitHub says is the newest. Its answers are only ever read as three numbers, so
//! nothing from them ends up in a path or an address.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u16, pub u16, pub u16);

impl Version {
    pub fn read(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| {
            let plain = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            part.parse().ok().filter(|_| plain)
        });
        let version = Self(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }

    /// As one number, to send in a message, and back.
    pub fn pack(self) -> usize {
        usize::from(self.0) << 32 | usize::from(self.1) << 16 | usize::from(self.2)
    }

    pub fn unpack(number: usize) -> Self {
        Self((number >> 32) as u16, (number >> 16) as u16, number as u16)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// What the "latest release" page leads to.
#[derive(Debug, PartialEq)]
pub enum Latest {
    Release(Version),
    /// The project has no releases yet.
    None,
    /// Somewhere unexpected.
    Unknown,
}

pub fn latest(leads_to: &str) -> Latest {
    match leads_to.split_once("/releases") {
        Some((_, "" | "/")) => Latest::None,
        Some((_, rest)) => {
            let version = rest.strip_prefix("/tag/v").and_then(Version::read);
            version.map_or(Latest::Unknown, Latest::Release)
        }
        None => Latest::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_three_plain_numbers_are_a_version() {
        assert_eq!(Version::read("2.10.0"), Some(Version(2, 10, 0)));
        assert!(Version(2, 10, 0) > Version(2, 9, 9));
        for odd in ["", "1.2", "1.2.3.4", "1.2.x", "1.2.+3", "1..3", "1.2.99999", "1.2.3/../..", " 1.2.3"] {
            assert_eq!(Version::read(odd), None, "{odd}");
        }
        for version in [Version(0, 0, 1), Version(65535, 7, 65535)] {
            assert_eq!(Version::unpack(version.pack()), version);
        }
    }

    #[test]
    fn knows_where_the_latest_page_leads() {
        let page = "https://github.com/Prathambist/RustedIslet/releases";
        assert_eq!(latest(page), Latest::None);
        assert_eq!(latest(&format!("{page}/tag/v1.2.3")), Latest::Release(Version(1, 2, 3)));
        for odd in ["", "https://github.com/login", &format!("{page}/tag/v1.2.3-beta"), &format!("{page}/tag/nightly")] {
            assert_eq!(latest(odd), Latest::Unknown, "{odd}");
        }
    }
}
