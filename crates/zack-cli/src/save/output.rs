use super::{Error, Scrub, flat};
use zack_proto::ErrorCode;

pub(super) fn failure(error: Error) -> Error {
    let reason = match error {
        Error::Api(ref api) if api.code == ErrorCode::Forbidden =>
            "This connection needs private access and permission to write. Run zack connect --switch, sign in as the same person and allow access to private issues and pages.".into(),
        Error::Api(ref api) if api.code == ErrorCode::NotFound =>
            "Zack could not find this session. A deleted chat cannot be saved again. Start a new conversation.".into(),
        Error::Network(message) => format!("{} Retry the same save.", message.split(" The change may have been saved.").next().unwrap_or_default()),
        other => other.to_string(),
    };
    let reason: String = flat(&Scrub::new().clean(&reason))
        .chars()
        .take(400)
        .collect();
    Error::invalid(format!("NOT SAVED: {reason}"))
}
