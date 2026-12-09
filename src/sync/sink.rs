//! Operation-log sinks used by command writers and tests.

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::Path;

use crate::error::AppResult;

use super::Op;

pub trait OpSink: Send {
    fn append_group(&mut self, operations: &[Op]) -> AppResult<()>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoopSink;

impl OpSink for NoopSink {
    fn append_group(&mut self, _operations: &[Op]) -> AppResult<()> {
        Ok(())
    }
}

#[derive(Debug)]
pub struct FileSink {
    file: File,
}

impl FileSink {
    pub fn open(path: &Path) -> AppResult<Self> {
        Ok(Self {
            file: OpenOptions::new().create(true).append(true).open(path)?,
        })
    }
}

impl OpSink for FileSink {
    fn append_group(&mut self, operations: &[Op]) -> AppResult<()> {
        for operation in operations {
            self.file.write_all(operation.to_json_line().as_bytes())?;
        }
        self.file.flush()?;
        self.file.sync_data()?;
        Ok(())
    }
}
