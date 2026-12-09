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
        Ulid::new()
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
