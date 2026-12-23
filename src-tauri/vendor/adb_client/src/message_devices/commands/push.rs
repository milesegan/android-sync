use std::{io::Read, time::SystemTime};

use crate::{
    Result, RustADBError,
    message_devices::{
        adb_message_device::ADBMessageDevice, adb_message_transport::ADBMessageTransport,
        message_commands::MessageSubcommand, utils::BinaryEncodable,
    },
};

impl<T: ADBMessageTransport> ADBMessageDevice<T> {
    pub(crate) fn push<R: Read, A: AsRef<str>>(&self, stream: R, path: A) -> Result<()> {
        let Ok(last_modified) = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH) else {
            return Err(RustADBError::ADBRequestFailed(
                "SystemTime before unix epoch".into(),
            ));
        };
        self.push_with_mtime(stream, path, u32::try_from(last_modified.as_secs())?)
    }

    /// Push `stream` to `path` and have the device set the file's modification
    /// time to `mtime` (seconds since the Unix epoch) once it is written.
    pub(crate) fn push_with_mtime<R: Read, A: AsRef<str>>(
        &self,
        stream: R,
        path: A,
        mtime: u32,
    ) -> Result<()> {
        let mut session = self.open_synchronization_session()?;

        let path_header = format!("{},0777", path.as_ref());

        let send_buffer = MessageSubcommand::Send.with_arg(u32::try_from(path_header.len())?);
        let mut send_buffer = send_buffer.encode();
        send_buffer.append(&mut path_header.as_bytes().to_vec());

        session.send_write_and_expect_okay(&send_buffer)?;

        session.push_file(stream, mtime)?;
        session.end_transaction()?;

        Ok(())
    }
}
