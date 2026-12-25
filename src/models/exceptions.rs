// Error types for the legendary models layer.
//
// Port of legendary/models/exceptions.py.
//
// Deviations:
// - InvalidCredentialsError carries the EGS `errorCode` string returned by
//   the login response (Python raises InvalidCredentialsError(j['errorCode'])),
//   and its Display includes the code.

use thiserror::Error;

/// Raised when the Epic account credentials are invalid or rejected by the
/// OAuth / login flow.
///
/// Carries the EGS `errorCode` string returned by the login response,
/// mirroring Python's InvalidCredentialsError(j['errorCode']).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Error)]
#[error("invalid credentials (code: {0})")]
pub struct InvalidCredentialsError(pub String);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_credentials_carries_error_code() {
        let err = InvalidCredentialsError("errors.com.epicgames.oauth.invalid_credentials".to_string());
        let displayed = err.to_string();
        assert!(displayed.contains("invalid credentials"));
        assert!(displayed.contains("errors.com.epicgames.oauth.invalid_credentials"));
    }

    #[test]
    fn invalid_credentials_displays_code() {
        let err = InvalidCredentialsError("unknown".to_string());
        assert_eq!(err.to_string(), "invalid credentials (code: unknown)");
    }
}