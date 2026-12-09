use std::fmt;
use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

use super::ReplicaId;

pub const FAR_FUTURE_THRESHOLD_MS: u64 = 300_000;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Hlc {
    pub wall_ms: u64,
    pub counter: u32,
    pub replica: ReplicaId,
}

#[derive(Debug, Error)]
pub enum ParseHlcError {
    #[error("HLC must use the fixed-width wall-counter-replica format")]
    InvalidFormat,
    #[error("invalid HLC wall time")]
    Wall(#[source] std::num::ParseIntError),
    #[error("invalid HLC counter")]
    Counter(#[source] std::num::ParseIntError),
    #[error("invalid HLC replica")]
    Replica(#[source] ulid::DecodeError),
}

impl fmt::Display for Hlc {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:016}-{:010}-{}", self.wall_ms, self.counter, self.replica)
    }
}

impl FromStr for Hlc {
    type Err = ParseHlcError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.len() != 54 || !value.is_ascii() || value.as_bytes()[16] != b'-' || value.as_bytes()[27] != b'-' {
            return Err(ParseHlcError::InvalidFormat);
        }
        let wall_ms = value[..16].parse().map_err(ParseHlcError::Wall)?;
        let counter = value[17..27].parse().map_err(ParseHlcError::Counter)?;
        let replica = value[28..].parse().map_err(ParseHlcError::Replica)?;
        Ok(Self { wall_ms, counter, replica })
    }
}

impl Serialize for Hlc {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Hlc {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(D::Error::custom)
    }
}

#[derive(Clone, Debug)]
pub struct HlcClock {
    replica: ReplicaId,
    last: Option<Hlc>,
}

impl HlcClock {
    pub const fn new(replica: ReplicaId) -> Self {
        Self { replica, last: None }
    }

    pub const fn last(&self) -> Option<Hlc> {
        self.last
    }

    pub fn tick(&mut self, now_ms: u64) -> Hlc {
        let (wall_ms, counter) = match self.last {
            None => (now_ms, 0),
            Some(last) if now_ms > last.wall_ms => (now_ms, 0),
            Some(last) => (
                last.wall_ms,
                last.counter.checked_add(1).expect("HLC counter exhausted within one millisecond"),
            ),
        };
        let next = Hlc {
            wall_ms,
            counter,
            replica: self.replica,
        };
        self.last = Some(next);
        next
    }

    pub fn observe(&mut self, remote: Hlc) {
        if self.last.is_none_or(|last| remote > last) {
            self.last = Some(remote);
        }
    }
}

pub const fn is_far_future(remote: &Hlc, now_ms: u64) -> bool {
    remote.wall_ms.saturating_sub(now_ms) > FAR_FUTURE_THRESHOLD_MS
}
