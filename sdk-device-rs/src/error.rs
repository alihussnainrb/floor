/// What can go wrong talking to Floor.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Claimed, waiting in quarantine for an operator to let it in. Try again in a few minutes.
    #[error("waiting for approval")]
    Pending,
    /// Revoked: no tokens until it claims again (after a factory reset, with a new key).
    #[error("the device was revoked; it must claim again")]
    Revoked,
    /// The assertion was refused: its signature, audience or the device's clock is wrong.
    #[error("Floor refused the assertion (check the signature, Floor's URL and the clock)")]
    Unauthorized,
    /// The project rejected this key or certificate before, or blocks its CA (claim, 403).
    #[error("the project refused this device: {0}")]
    Refused(String),
    /// The hardware ID is registered with another key (claim, 409).
    #[error("{0}")]
    Conflict(String),
    /// Any other error answer from Floor.
    #[error("Floor answered {status} {code}: {message}")]
    Api {
        status: u16,
        code: String,
        message: String,
    },
    /// The HTTP request didn't get an answer.
    #[error("HTTP: {0}")]
    Http(#[from] reqwest::Error),
    /// The MQTT connection failed or isn't up.
    #[error("MQTT: {0}")]
    Mqtt(String),
    /// Not connected to the broker right now; try again after `Event::Connected`.
    #[error("not connected")]
    NotConnected,
    /// The connection was closed.
    #[error("the connection is closed")]
    Closed,
    #[error("bad configuration: {0}")]
    Config(String),
    /// A reading or message Floor wouldn't take: not a JSON object, or over 64 KiB.
    #[error("reading: {0}")]
    Reading(String),
    #[error("device key: {0}")]
    Key(String),
    #[error("update: {0}")]
    Update(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
