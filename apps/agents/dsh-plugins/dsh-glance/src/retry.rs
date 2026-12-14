use std::error::Error;
use std::fmt;
use std::time::Duration;

pub const MAX_RETRIES: usize = 5;
pub const RETRY_STEP_SECS: u64 = 5;
pub const RETRY_DELAYS: [Duration; MAX_RETRIES] = [
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(15),
    Duration::from_secs(20),
    Duration::from_secs(25),
];

#[derive(Debug, Eq, PartialEq)]
pub enum RetryFailure<CredentialError, ConnectionError> {
    CredentialLoad(CredentialError),
    Connection(ConnectionError),
}

impl<CredentialError, ConnectionError> fmt::Display
    for RetryFailure<CredentialError, ConnectionError>
where
    CredentialError: fmt::Display,
    ConnectionError: fmt::Display,
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CredentialLoad(error) => {
                write!(formatter, "failed to reload DSH credentials: {error}")
            }
            Self::Connection(error) => write!(
                formatter,
                "DSH connection failed after {MAX_RETRIES} retries: {error}"
            ),
        }
    }
}

impl<CredentialError, ConnectionError> Error for RetryFailure<CredentialError, ConnectionError>
where
    CredentialError: Error + 'static,
    ConnectionError: Error + 'static,
{
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::CredentialLoad(error) => Some(error),
            Self::Connection(error) => Some(error),
        }
    }
}

pub fn retry_with_reloaded_credentials<Credentials, Output, CredentialError, ConnectionError>(
    mut reload_credentials: impl FnMut() -> Result<Credentials, CredentialError>,
    mut connect: impl FnMut(Credentials) -> Result<Output, ConnectionError>,
    mut wait: impl FnMut(Duration),
) -> Result<Output, RetryFailure<CredentialError, ConnectionError>> {
    let mut last_failure = None;

    for delay in RETRY_DELAYS {
        wait(delay);
        match reload_credentials() {
            Ok(credentials) => match connect(credentials) {
                Ok(output) => return Ok(output),
                Err(error) => last_failure = Some(RetryFailure::Connection(error)),
            },
            Err(error) => last_failure = Some(RetryFailure::CredentialLoad(error)),
        }
    }

    Err(last_failure.expect("the retry schedule always has at least one retry"))
}

#[cfg(test)]
mod tests {
    use super::{retry_with_reloaded_credentials, RetryFailure, RETRY_DELAYS};
    use std::cell::Cell;
    use std::time::Duration;

    #[test]
    fn delays_are_exactly_five_linear_steps() {
        assert_eq!(
            RETRY_DELAYS,
            [
                Duration::from_secs(5),
                Duration::from_secs(10),
                Duration::from_secs(15),
                Duration::from_secs(20),
                Duration::from_secs(25),
            ]
        );
    }

    #[test]
    fn every_retry_waits_and_reloads_credentials_before_connecting() {
        let reload_count = Cell::new(0);
        let connection_count = Cell::new(0);
        let mut waits = Vec::new();
        let result = retry_with_reloaded_credentials(
            || {
                reload_count.set(reload_count.get() + 1);
                Ok::<_, &'static str>(reload_count.get())
            },
            |credentials| {
                assert_eq!(credentials, connection_count.get() + 1);
                connection_count.set(connection_count.get() + 1);
                Err::<(), _>("service unavailable")
            },
            |delay| waits.push(delay),
        );

        assert_eq!(result, Err(RetryFailure::Connection("service unavailable")));
        assert_eq!(reload_count.get(), 5);
        assert_eq!(connection_count.get(), 5);
        assert_eq!(waits, RETRY_DELAYS);
    }

    #[test]
    fn credential_read_failures_are_retried_and_success_stops_the_schedule() {
        let reload_count = Cell::new(0);
        let connection_count = Cell::new(0);
        let mut waits = Vec::new();
        let result = retry_with_reloaded_credentials(
            || {
                reload_count.set(reload_count.get() + 1);
                if reload_count.get() == 1 {
                    Err("launch URL temporarily unavailable")
                } else {
                    Ok(reload_count.get())
                }
            },
            |credentials| {
                connection_count.set(connection_count.get() + 1);
                Ok::<_, &'static str>(credentials)
            },
            |delay| waits.push(delay),
        );

        assert_eq!(result, Ok(2));
        assert_eq!(reload_count.get(), 2);
        assert_eq!(connection_count.get(), 1);
        assert_eq!(waits, RETRY_DELAYS[..2]);
    }
}
