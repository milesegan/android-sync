use std::{
    collections::HashMap,
    path::Path,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

use crate::{
    Result, RustADBError,
    message_devices::{
        adb_message_transport::ADBMessageTransport,
        adb_session::{ADBSession, ADBSessionOpener},
        adb_transport_message::{
            ADBTransportMessage, AUTH_RSAPUBLICKEY, AUTH_SIGNATURE, AUTH_TOKEN, MAX_PAYLOAD_SIZE,
        },
        commands::ForwardListener,
        message_commands::MessageCommand,
        message_dispatcher::MessageDispatcher,
        models::{ADBRsaKey, read_adb_private_key},
    },
    models::{ADBLocalCommand, HostFeatures},
};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Device information obtained during the connection handshake.
#[derive(Debug)]
pub(crate) struct ConnectionInfo {
    /// Maximum message payload size, negotiated with the device.
    pub(crate) max_payload_size: usize,
    /// Features advertised by the device.
    pub(crate) features: Vec<HostFeatures>,
}

/// Generic structure representing an ADB device reachable over an [`ADBMessageTransport`].
/// Structure is totally agnostic over which transport is truly used.
#[derive(Debug)]
pub struct ADBMessageDevice<T: ADBMessageTransport> {
    transport: T,
    /// Maximum message payload size, negotiated with the device during the connection.
    max_payload_size: usize,
    /// Features advertised by the device during the connection.
    features: Vec<HostFeatures>,
    /// Reads every message received, and routes it to the session it belongs to.
    dispatcher: MessageDispatcher,
    /// Host listeners of forwards, by host port. They live as long as the device.
    forwards: Mutex<HashMap<u16, ForwardListener>>,
}

impl<T: ADBMessageTransport> ADBMessageDevice<T> {
    /// Instantiate a new [`ADBMessageDevice`]
    pub fn new<P: AsRef<Path>>(mut transport: T, adb_private_key_path: P) -> Result<Self> {
        let private_key = if let Some(private_key) = read_adb_private_key(&adb_private_key_path)? {
            private_key
        } else {
            log::warn!(
                "No private key found at path {}. Generating a new random.",
                adb_private_key_path.as_ref().display()
            );
            ADBRsaKey::new_random()?
        };

        let connection = match Self::connect(&mut transport, &private_key) {
            Ok(connection) => connection,
            Err(e) => {
                // Best effort here
                let _ = transport.disconnect();
                return Err(e);
            }
        };

        Self::from_connected_transport(transport.clone(), connection).inspect_err(|_| {
            // Best effort here
            let _ = transport.disconnect();
        })
    }

    /// Instantiate a new [`ADBMessageDevice`] from a transport on which the connection handshake is done, and
    /// start reading its messages.
    pub(crate) fn from_connected_transport(
        transport: T,
        connection: ConnectionInfo,
    ) -> Result<Self> {
        let dispatcher = MessageDispatcher::start(transport.clone(), connection.max_payload_size)?;
        Ok(Self {
            transport,
            max_payload_size: connection.max_payload_size,
            features: connection.features,
            dispatcher,
            forwards: Mutex::default(),
        })
    }

    pub(crate) const fn transport(&self) -> &T {
        &self.transport
    }

    /// Features advertised by the device during the connection.
    pub(crate) fn features(&self) -> &[HostFeatures] {
        &self.features
    }

    /// Send initial connect, and return device information obtained during the handshake
    fn connect(transport: &mut T, private_key: &ADBRsaKey) -> Result<ConnectionInfo> {
        transport.connect()?;

        let message = ADBTransportMessage::try_new(
            MessageCommand::Cnxn,
            0x0100_0000,
            MAX_PAYLOAD_SIZE,
            format!("host::{}\0", env!("CARGO_PKG_NAME")).as_bytes(),
        )?;

        transport.write_message(message)?;

        let message = Self::read_handshake_message(transport)?;

        // Check if a client is requesting a secure connection and upgrade it if necessary
        match message.header().command() {
            MessageCommand::Stls => {
                transport.write_message(ADBTransportMessage::try_new(
                    MessageCommand::Stls,
                    1,
                    0,
                    &[],
                )?)?;
                transport.upgrade_connection()?;
                log::debug!("Connection successfully upgraded from TCP to TLS");

                let message = Self::read_handshake_message(transport)?;
                Self::handle_connection(&message)
            }
            MessageCommand::Cnxn => {
                log::debug!("Unencrypted connection established");
                Self::handle_connection(&message)
            }
            MessageCommand::Auth => {
                log::debug!("Authentication required");
                Self::auth_handshake(transport, message, private_key)
            }
            _ => Err(crate::RustADBError::WrongResponseReceived(
                "Expected CNXN, STLS or AUTH command".to_string(),
                message.header().command().to_string(),
            )),
        }
    }

    /// Read the next handshake message (`CNXN`, `AUTH` or `STLS`) within [`HANDSHAKE_TIMEOUT`].
    ///
    /// Stream messages (`OKAY`, `WRTE`, `CLSE`) can still be in flight from a previous connection that was not
    /// properly closed.
    fn read_handshake_message(transport: &mut T) -> Result<ADBTransportMessage> {
        Self::read_handshake_message_until(transport, Instant::now() + HANDSHAKE_TIMEOUT)
    }

    fn read_handshake_message_until(
        transport: &mut T,
        deadline: Instant,
    ) -> Result<ADBTransportMessage> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            // USB treats a timeout rounded down to zero milliseconds as unbounded.
            if remaining.as_millis() == 0 {
                return Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into());
            }
            let message = transport.read_message_with_timeout(remaining)?;

            match message.header().command() {
                MessageCommand::Okay | MessageCommand::Write | MessageCommand::Clse => {
                    log::debug!(
                        "discarding stale {} message received during handshake",
                        message.header().command()
                    );
                }
                _ => return Ok(message),
            }
        }
    }

    /// Authenticate with `private_key`, and return device information obtained during the handshake
    fn auth_handshake(
        transport: &mut T,
        message: ADBTransportMessage,
        private_key: &ADBRsaKey,
    ) -> Result<ConnectionInfo> {
        // At this point, we should have received an AUTH message with arg0 == 1
        let auth_message = match message.header().arg0() {
            AUTH_TOKEN => message,
            v => {
                return Err(RustADBError::ADBRequestFailed(format!(
                    "Received AUTH message with type != 1 ({v})"
                )));
            }
        };

        let sign = private_key.sign(auth_message.into_payload())?;

        let message = ADBTransportMessage::try_new(MessageCommand::Auth, AUTH_SIGNATURE, 0, &sign)?;

        transport.write_message(message)?;

        let received_response = Self::read_handshake_message(transport)?;

        if received_response.header().command() == MessageCommand::Cnxn {
            log::info!("Authentication OK");
            return Self::handle_connection(&received_response);
        }
        received_response.assert_command(MessageCommand::Auth)?;

        let mut pubkey = private_key.android_pubkey_encode()?.into_bytes();
        pubkey.push(b'\0');

        let message =
            ADBTransportMessage::try_new(MessageCommand::Auth, AUTH_RSAPUBLICKEY, 0, &pubkey)?;

        transport.write_message(message)?;

        let response = Self::read_handshake_message(transport)?;

        log::info!("Authentication OK");
        Self::handle_connection(&response)
    }

    /// Handle the `CNXN` message ending the connection handshake, and return device information it contains.
    fn handle_connection(message: &ADBTransportMessage) -> Result<ConnectionInfo> {
        message.assert_command(MessageCommand::Cnxn)?;

        // The device answers with the minimum between our maximum payload size and its own
        let max_payload_size = message.header().arg1().min(MAX_PAYLOAD_SIZE) as usize;
        log::debug!(
            "device info {}, maximum payload size {max_payload_size}",
            String::from_utf8_lossy(message.payload()),
        );

        Ok(ConnectionInfo {
            max_payload_size,
            features: banner_features(message.payload()),
        })
    }

    pub(crate) fn open_synchronization_session(&self) -> Result<ADBSession<T>> {
        self.open_session(&ADBLocalCommand::Sync)
    }

    /// Open a new ADB session with the given local command.
    pub(crate) fn open_session(&self, cmd: &ADBLocalCommand) -> Result<ADBSession<T>> {
        self.session_opener().open(cmd)
    }

    /// Return an opener of sessions on this device, usable from other threads.
    pub(crate) fn session_opener(&self) -> ADBSessionOpener<T> {
        ADBSessionOpener::new(
            self.transport.clone(),
            self.dispatcher.handle().clone(),
            self.max_payload_size,
        )
    }

    pub(crate) const fn dispatcher(&self) -> &MessageDispatcher {
        &self.dispatcher
    }

    /// Host listeners of forwards, by host port.
    pub(crate) fn forwards(&self) -> Result<MutexGuard<'_, HashMap<u16, ForwardListener>>> {
        self.forwards.lock().map_err(|_| RustADBError::PoisonError)
    }
}

/// Return features advertised in a device banner.
///
/// Banner looks like `device::ro.product.name=x;ro.product.model=y;features=shell_v2,cmd`, older devices
/// do not advertise any feature and may end it with a NUL byte.
fn banner_features(banner: &[u8]) -> Vec<HostFeatures> {
    let banner = banner.split(|&b| b == 0).next().unwrap_or_default();

    banner
        .splitn(3, |&b| b == b':')
        .nth(2)
        .and_then(|properties| {
            properties
                .split(|&b| b == b';')
                .find_map(|property| property.strip_prefix(b"features="))
        })
        .map(HostFeatures::parse_list)
        .unwrap_or_default()
}

impl<T: ADBMessageTransport> Drop for ADBMessageDevice<T> {
    fn drop(&mut self) {
        // Stop accepting forwarded connections, before the sessions they would open fail
        if let Ok(forwards) = self.forwards.get_mut() {
            forwards.clear();
        }
        // The reader must release the transport before it gets disconnected
        self.dispatcher.stop();
        // Best effort here
        let _ = self.transport.disconnect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ADBTransport;
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    };

    #[derive(Clone)]
    struct ScriptedTransport {
        incoming: Arc<Mutex<VecDeque<ADBTransportMessage>>>,
        sent: Arc<Mutex<Vec<MessageCommand>>>,
    }

    impl ADBTransport for ScriptedTransport {
        fn connect(&mut self) -> Result<()> {
            Ok(())
        }

        fn disconnect(&mut self) -> Result<()> {
            Ok(())
        }
    }

    impl ADBMessageTransport for ScriptedTransport {
        fn read_message_with_timeout(&mut self, timeout: Duration) -> Result<ADBTransportMessage> {
            assert!(timeout.as_millis() > 0);
            self.incoming
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::TimedOut).into())
        }

        fn write_message_with_timeout(
            &mut self,
            message: ADBTransportMessage,
            _: Duration,
        ) -> Result<()> {
            self.sent.lock().unwrap().push(message.header().command());
            Ok(())
        }
    }

    #[test]
    fn handshake_skips_interrupted_stream_packets_and_authenticates() {
        use MessageCommand::{Auth, Clse, Cnxn, Okay, Write};

        let incoming = [
            ADBTransportMessage::try_new(Clse, 1, 2, &[]).unwrap(),
            ADBTransportMessage::try_new(Okay, 1, 2, &[]).unwrap(),
            ADBTransportMessage::try_new(Auth, AUTH_TOKEN, 0, &[0; 20]).unwrap(),
            ADBTransportMessage::try_new(Write, 1, 2, b"stale").unwrap(),
            ADBTransportMessage::try_new(Cnxn, 0, 0, b"device::").unwrap(),
        ];
        let mut transport = ScriptedTransport {
            incoming: Arc::new(Mutex::new(incoming.into())),
            sent: Arc::default(),
        };

        ADBMessageDevice::connect(&mut transport, &ADBRsaKey::new_random().unwrap()).unwrap();

        assert!(transport.incoming.lock().unwrap().is_empty());
        assert_eq!(*transport.sent.lock().unwrap(), [Cnxn, Auth]);
    }

    #[test]
    fn handshake_times_out_across_stale_packets() {
        use MessageCommand::{Clse, Okay, Write};

        let incoming = [
            ADBTransportMessage::try_new(Clse, 1, 2, &[]).unwrap(),
            ADBTransportMessage::try_new(Okay, 1, 2, &[]).unwrap(),
            ADBTransportMessage::try_new(Write, 1, 2, b"stale").unwrap(),
        ];
        let mut transport = ScriptedTransport {
            incoming: Arc::new(Mutex::new(incoming.into())),
            sent: Arc::default(),
        };

        let error = ADBMessageDevice::read_handshake_message_until(
            &mut transport,
            Instant::now(),
        )
        .unwrap_err();
        assert!(matches!(error, RustADBError::IOError(e) if e.kind() == std::io::ErrorKind::TimedOut));
    }

    #[test]
    fn auth_handshake_rejects_unexpected_post_signature_reply() {
        use MessageCommand::{Auth, Cnxn, Stls};

        let incoming = [
            ADBTransportMessage::try_new(Auth, AUTH_TOKEN, 0, &[0; 20]).unwrap(),
            ADBTransportMessage::try_new(Stls, 1, 0, &[]).unwrap(),
        ];
        let mut transport = ScriptedTransport {
            incoming: Arc::new(Mutex::new(incoming.into())),
            sent: Arc::default(),
        };

        let error =
            ADBMessageDevice::connect(&mut transport, &ADBRsaKey::new_random().unwrap())
                .unwrap_err();
        assert!(matches!(
            error,
            RustADBError::WrongResponseReceived(actual, expected)
                if actual == "STLS" && expected == "AUTH"
        ));
        assert_eq!(*transport.sent.lock().unwrap(), [Cnxn, Auth]);
    }

    #[test]
    fn auth_handshake_reports_pending_authorization_as_wrong_response() {
        use MessageCommand::{Auth, Cnxn};

        let incoming = [
            ADBTransportMessage::try_new(Auth, AUTH_TOKEN, 0, &[0; 20]).unwrap(),
            ADBTransportMessage::try_new(Auth, AUTH_TOKEN, 0, &[1; 20]).unwrap(),
            ADBTransportMessage::try_new(Auth, AUTH_TOKEN, 0, &[2; 20]).unwrap(),
        ];
        let mut transport = ScriptedTransport {
            incoming: Arc::new(Mutex::new(incoming.into())),
            sent: Arc::default(),
        };

        let error =
            ADBMessageDevice::connect(&mut transport, &ADBRsaKey::new_random().unwrap())
                .unwrap_err();
        assert!(matches!(
            error,
            RustADBError::WrongResponseReceived(actual, expected)
                if actual == "AUTH" && expected == "CNXN"
        ));
        assert_eq!(*transport.sent.lock().unwrap(), [Cnxn, Auth, Auth]);
    }

    #[test]
    fn test_banner_features() {
        assert_eq!(
            banner_features(
                b"device::ro.product.name=x;ro.product.model=y;ro.product.device=z;features=abb,shell_v2,cmd"
            ),
            [HostFeatures::ShellV2, HostFeatures::Cmd]
        );
    }

    #[test]
    fn test_banner_features_nul_terminated() {
        assert_eq!(
            banner_features(b"device::ro.product.name=x;features=shell_v2;\0"),
            [HostFeatures::ShellV2]
        );
    }

    #[test]
    fn test_banner_without_features() {
        assert_eq!(
            banner_features(b"device::ro.product.name=x;ro.product.model=y;\0"),
            Vec::<HostFeatures>::new()
        );
        assert_eq!(banner_features(b"device::"), Vec::<HostFeatures>::new());
        assert_eq!(banner_features(b""), Vec::<HostFeatures>::new());
    }
}
