use std::fmt;
use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use ulid::Ulid;

/// Source of ULIDs used by the sync layer.
pub trait UlidGenerator {
    fn next_ulid(&mut self) -> Ulid;
}

/// ULID generator backed by the operating system's random source and clock.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemUlidGenerator;

impl UlidGenerator for SystemUlidGenerator {
    fn next_ulid(&mut self) -> Ulid {
        Ulid::generate()
    }
}

/// ULID generator that never goes backwards within one process, even inside one millisecond.
///
/// The wall time comes from the application clock (`RS_TICKETS_NOW` in tests), so identifiers
/// generated for one command group sort in generation order.
pub struct MonotonicUlidGenerator {
    inner: ulid::Generator,
}

impl MonotonicUlidGenerator {
    pub const fn new() -> Self {
        Self {
            inner: ulid::Generator::new(),
        }
    }
}

impl Default for MonotonicUlidGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for MonotonicUlidGenerator {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("MonotonicUlidGenerator").finish_non_exhaustive()
    }
}

impl UlidGenerator for MonotonicUlidGenerator {
    fn next_ulid(&mut self) -> Ulid {
        let now = crate::clock::now()
            .ok()
            .and_then(|time| std::time::SystemTime::try_from(time).ok())
            .unwrap_or_else(std::time::SystemTime::now);
        self.inner
            .generate_from_datetime(now)
            .expect("ULID random component exhausted within one millisecond")
    }
}

macro_rules! ulid_newtype {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(Ulid);

        impl $name {
            pub const fn from_ulid(value: Ulid) -> Self {
                Self(value)
            }

            pub const fn from_u128(value: u128) -> Self {
                Self(Ulid(value))
            }

            pub fn generate(generator: &mut impl UlidGenerator) -> Self {
                Self(generator.next_ulid())
            }

            pub const fn as_ulid(self) -> Ulid {
                self.0
            }

            pub fn suffix4(self) -> String {
                let text = self.to_string();
                text[text.len() - 4..].to_owned()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(formatter)
            }
        }

        impl FromStr for $name {
            type Err = ulid::DecodeError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                value.parse().map(Self)
            }
        }

        impl Serialize for $name {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer,
            {
                serializer.serialize_str(&self.to_string())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>,
            {
                let value = String::deserialize(deserializer)?;
                value.parse().map_err(D::Error::custom)
            }
        }
    };
}

ulid_newtype!(ReplicaId);
ulid_newtype!(OpId);
ulid_newtype!(EntityUid);

#[cfg(test)]
mod tests {
    use super::EntityUid;

    #[test]
    fn existing_ulid_string_round_trips() {
        let existing = "01D39ZY06FGSCTVN4T2V9PKHFZ";

        let parsed = existing.parse::<EntityUid>().expect("valid existing ULID");

        assert_eq!(parsed.to_string(), existing);
    }
}
