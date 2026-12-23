use serde::ser::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("data format error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("mail server: {0}")]
    Mail(String),
    #[error("credential store: {0}")]
    Credentials(String),
    #[error("{0}")]
    SignIn(String),
    #[error("{0}")]
    Validation(String),
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;

/// Only sync needs to distinguish a rejected sign-in from a broken connection.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncFailure {
    message: String,
    needs_sign_in: bool,
}

impl From<AppError> for SyncFailure {
    fn from(error: AppError) -> Self {
        Self {
            message: error.to_string(),
            needs_sign_in: matches!(error, AppError::SignIn(_) | AppError::Credentials(_)),
        }
    }
}
