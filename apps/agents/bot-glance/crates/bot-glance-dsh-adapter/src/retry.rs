use std::error::Error;
use std::fmt;
use std::time::Duration;

pub const MAX_RETRIES: usize = RETRY_DELAYS.len();
pub const RETRY_STEP_SECS: u64 = 5;
pub const RETRY_DELAYS: [Duration; 5] = [
    Duration::from_secs(RETRY_STEP_SECS),
    Duration::from_secs(RETRY_STEP_SECS * 2),
    Duration::from_secs(RETRY_STEP_SECS * 3),
    Duration::from_secs(RETRY_STEP_SECS * 4),
    Duration::from_secs(RETRY_STEP_SECS * 5),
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

/// 连接策略：立即尝试一次，失败后按 5/10/15/20/25 秒线性退避最多重试 5 次，
/// 每次重试前重新读取凭据。`wait` 会在每次重试前被调用一次，因此也适合作为
/// 「第 k/5 次重试」状态通知点。`is_terminal` 为真的失败（例如凭据缺失/失效）
/// 不再重试，也不进入退避等待，直接返回给调用方。
pub async fn connect_with_retries<
    Credentials,
    Output,
    CredentialError,
    ConnectionError,
    LoadCredentials,
    Connect,
    ConnectionFuture,
    Wait,
    WaitFuture,
>(
    mut reload_credentials: LoadCredentials,
    mut connect: Connect,
    mut wait: Wait,
    is_terminal: impl Fn(&RetryFailure<CredentialError, ConnectionError>) -> bool,
) -> Result<Output, RetryFailure<CredentialError, ConnectionError>>
where
    LoadCredentials: FnMut() -> Result<Credentials, CredentialError>,
    Connect: FnMut(Credentials) -> ConnectionFuture,
    ConnectionFuture: std::future::Future<Output = Result<Output, ConnectionError>>,
    Wait: FnMut(Duration) -> WaitFuture,
    WaitFuture: std::future::Future<Output = ()>,
{
    let mut last_failure = match reload_credentials() {
        Ok(credentials) => match connect(credentials).await {
            Ok(output) => return Ok(output),
            Err(error) => RetryFailure::Connection(error),
        },
        Err(error) => RetryFailure::CredentialLoad(error),
    };
    if is_terminal(&last_failure) {
        return Err(last_failure);
    }

    for delay in RETRY_DELAYS {
        wait(delay).await;
        last_failure = match reload_credentials() {
            Ok(credentials) => match connect(credentials).await {
                Ok(output) => return Ok(output),
                Err(error) => RetryFailure::Connection(error),
            },
            Err(error) => RetryFailure::CredentialLoad(error),
        };
        if is_terminal(&last_failure) {
            return Err(last_failure);
        }
    }

    Err(last_failure)
}

#[cfg(test)]
mod tests {
    use super::{connect_with_retries, RetryFailure, RETRY_DELAYS};
    use std::cell::{Cell, RefCell};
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

    #[tokio::test]
    async fn async_attempt_runs_immediately_then_retries_five_times_linearly() {
        let reload_count = Cell::new(0);
        let connection_count = Cell::new(0);
        let waits = RefCell::new(Vec::new());
        let result = connect_with_retries(
            || {
                reload_count.set(reload_count.get() + 1);
                Ok::<_, &'static str>(reload_count.get())
            },
            |credentials| {
                assert_eq!(credentials, connection_count.get() + 1);
                connection_count.set(connection_count.get() + 1);
                async { Err::<(), _>("service unavailable") }
            },
            |delay| {
                waits.borrow_mut().push(delay);
                std::future::ready(())
            },
            |_| false,
        )
        .await;

        assert_eq!(result, Err(RetryFailure::Connection("service unavailable")));
        assert_eq!(reload_count.get(), 1 + RETRY_DELAYS.len());
        assert_eq!(connection_count.get(), 1 + RETRY_DELAYS.len());
        assert_eq!(*waits.borrow(), RETRY_DELAYS);
    }

    #[tokio::test]
    async fn async_attempt_succeeds_without_waiting() {
        let reload_count = Cell::new(0);
        let waits = RefCell::new(Vec::new());
        let result = connect_with_retries(
            || {
                reload_count.set(reload_count.get() + 1);
                Ok::<_, &'static str>("credentials")
            },
            |credentials| async move { Ok::<_, &'static str>(credentials) },
            |delay| {
                waits.borrow_mut().push(delay);
                std::future::ready(())
            },
            |_| false,
        )
        .await;

        assert_eq!(result, Ok("credentials"));
        assert_eq!(reload_count.get(), 1);
        assert!(waits.borrow().is_empty());
    }

    #[tokio::test]
    async fn async_retry_reloads_credentials_before_every_attempt() {
        let reload_count = Cell::new(0);
        let waits = RefCell::new(Vec::new());
        let result = connect_with_retries(
            || {
                reload_count.set(reload_count.get() + 1);
                if reload_count.get() == 1 {
                    Err("launch URL temporarily unavailable")
                } else {
                    Ok(reload_count.get())
                }
            },
            |credentials| async move { Ok::<_, &'static str>(credentials) },
            |delay| {
                waits.borrow_mut().push(delay);
                std::future::ready(())
            },
            |_| false,
        )
        .await;

        assert_eq!(result, Ok(2));
        assert_eq!(reload_count.get(), 2);
        assert_eq!(*waits.borrow(), RETRY_DELAYS[..1]);
    }

    #[tokio::test]
    async fn terminal_failures_return_without_retrying_or_waiting() {
        let reload_count = Cell::new(0);
        let waits = RefCell::new(Vec::new());
        let result = connect_with_retries(
            || {
                reload_count.set(reload_count.get() + 1);
                Err::<(), _>("credentials missing")
            },
            |()| async { Ok::<(), &'static str>(()) },
            |delay| {
                waits.borrow_mut().push(delay);
                std::future::ready(())
            },
            |failure| matches!(failure, RetryFailure::CredentialLoad(_)),
        )
        .await;

        assert_eq!(
            result,
            Err(RetryFailure::CredentialLoad("credentials missing"))
        );
        assert_eq!(reload_count.get(), 1);
        assert!(waits.borrow().is_empty());
    }
}
