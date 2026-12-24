//! The OCS envelope and the shared handling of answers: status codes, headers and the JSON inside.
//!
//! Every OCS request carries `OCS-APIRequest: true` (or Nextcloud refuses it as a possible CSRF) and asks for JSON.
//! OCS v2 answers with the HTTP status matching the envelope's `statuscode`, and wraps its data as
//! `{"ocs": {"meta": {...}, "data": ...}}`.

use crate::{Error, Result};
use reqwest::header::HeaderMap;
use serde::de::DeserializeOwned;
use serde::Deserialize;

pub(crate) trait OcsRequest {
    fn ocs(self) -> Self;
}

impl OcsRequest for reqwest::RequestBuilder {
    fn ocs(self) -> Self {
        self.header("OCS-APIRequest", "true").header(reqwest::header::ACCEPT, "application/json")
    }
}

#[derive(Deserialize)]
struct Envelope<T> {
    ocs: Body<T>,
}

#[derive(Deserialize)]
struct Body<T> {
    data: T,
}

#[derive(Deserialize)]
struct Meta {
    #[serde(default)]
    message: Option<String>,
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    ocs: ErrorBody,
}

#[derive(Deserialize)]
struct ErrorBody {
    meta: Meta,
    #[serde(default)]
    data: serde_json::Value,
}

/// An answer's data, with the headers some endpoints carry state in (the chat's offsets, the Talk hash).
pub(crate) struct Answer<T> {
    pub data: T,
    pub headers: HeaderMap,
}

/// What came back: an answer, or `304 Not Modified` (the chat's "nothing new").
pub(crate) enum Outcome<T> {
    Answer(Answer<T>),
    NotModified { headers: HeaderMap },
}

/// Sends an OCS request and reads its envelope; any status but 2xx is an error.
pub(crate) async fn send<T: DeserializeOwned>(request: reqwest::RequestBuilder, what: &'static str) -> Result<Answer<T>> {
    match send_allowing_not_modified(request, what).await? {
        Outcome::Answer(answer) => Ok(answer),
        Outcome::NotModified { .. } => Err(Error::Status { what, status: 304, message: None }),
    }
}

pub(crate) async fn send_allowing_not_modified<T: DeserializeOwned>(
    request: reqwest::RequestBuilder,
    what: &'static str,
) -> Result<Outcome<T>> {
    let response = request.ocs().send().await?;
    let status = response.status();
    let headers = response.headers().clone();
    if status == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(Outcome::NotModified { headers });
    }
    let body = response.bytes().await?;
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(Error::Unauthorized { what });
    }
    if !status.is_success() {
        return Err(refused(what, status, &body));
    }
    let data = read_data(&body, what)?;
    Ok(Outcome::Answer(Answer { data, headers }))
}

/// Sends an OCS request as [`send`] does; a refusal comes back with Talk's name for its reason beside it
/// (`data.error`: `password`, `type`), for a request that acts on one.
pub(crate) async fn send_with_reason<T: DeserializeOwned>(request: reqwest::RequestBuilder, what: &'static str) -> std::result::Result<Answer<T>, (Error, Option<String>)> {
    let response = request.ocs().send().await.map_err(|error| (Error::from(error), None))?;
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.bytes().await.map_err(|error| (Error::from(error), None))?;
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err((Error::Unauthorized { what }, None));
    }
    if !status.is_success() {
        return Err((refused(what, status, &body), error_reason(&body)));
    }
    let data = read_data(&body, what).map_err(|error| (error, None))?;
    Ok(Answer { data, headers })
}

/// The error for an answer that is not a success: [`Error::NotOffered`] where Nextcloud says it has no such endpoint
/// (404 with the envelope's status 998, as for a route of an app that is off), else [`Error::Status`].
fn refused(what: &'static str, status: reqwest::StatusCode, body: &[u8]) -> Error {
    if status == reqwest::StatusCode::NOT_FOUND && meta_code(body) == Some(998) {
        return Error::NotOffered { what };
    }
    Error::Status { what, status: status.as_u16(), message: error_message(body) }
}

/// The envelope's `meta.statuscode`, where the answer is an OCS envelope.
fn meta_code(body: &[u8]) -> Option<i64> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    value.get("ocs")?.get("meta")?.get("statuscode")?.as_i64()
}

/// Talk's name for why it refused, `data.error`, where it gives one.
fn error_reason(body: &[u8]) -> Option<String> {
    let envelope: ErrorEnvelope = serde_json::from_slice(body).ok()?;
    envelope.ocs.data.get("error")?.as_str().filter(|text| !text.is_empty()).map(str::to_string)
}

/// Sends an OCS request whose answer may be `204 No Content`: `None` then.
pub(crate) async fn send_optional<T: DeserializeOwned>(request: reqwest::RequestBuilder, what: &'static str) -> Result<Option<T>> {
    let response = request.ocs().send().await?;
    let status = response.status();
    let body = response.bytes().await?;
    if status == reqwest::StatusCode::NO_CONTENT || (status.is_success() && body.is_empty()) {
        return Ok(None);
    }
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(Error::Unauthorized { what });
    }
    if !status.is_success() {
        return Err(refused(what, status, &body));
    }
    read_data(&body, what).map(Some)
}

/// The data in an answer's envelope, read leniently (`serde_lenient::from_value`).
fn read_data<T: DeserializeOwned>(body: &[u8], what: &'static str) -> Result<T> {
    let protocol = |error: serde_json::Error| Error::Protocol { what, detail: error.to_string() };
    let envelope: Envelope<serde_json::Value> = serde_json::from_slice(body).map_err(protocol)?;
    crate::serde_lenient::from_value(envelope.ocs.data).map_err(protocol)
}

/// The most telling text in an error's envelope: `data.message` where Talk words the reason (a password the policy
/// refuses, a picture that is not square), else `data.error` where it names one (`type`, `value`), else the meta
/// message.
fn error_message(body: &[u8]) -> Option<String> {
    let envelope: ErrorEnvelope = serde_json::from_slice(body).ok()?;
    let from_data = |key: &str| envelope.ocs.data.get(key).and_then(|value| value.as_str()).filter(|text| !text.is_empty()).map(str::to_string);
    from_data("message").or_else(|| from_data("error")).or(envelope.ocs.meta.message).filter(|text| !text.is_empty())
}

/// An integer header (`X-Chat-Last-Given`), when present and well formed.
pub(crate) fn header_i64(headers: &HeaderMap, name: &str) -> Option<i64> {
    headers.get(name)?.to_str().ok()?.trim().parse().ok()
}

pub(crate) fn header_string(headers: &HeaderMap, name: &str) -> Option<String> {
    Some(headers.get(name)?.to_str().ok()?.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_message_prefers_talks_reason() {
        let body = br#"{"ocs":{"meta":{"status":"failure","statuscode":400,"message":""},"data":{"error":"message"}}}"#;
        assert_eq!(error_message(body).as_deref(), Some("message"));
        let body = br#"{"ocs":{"meta":{"status":"failure","statuscode":400,"message":""},"data":{"error":"password","message":"Password needs to be at least 10 characters long."}}}"#;
        assert_eq!(error_message(body).as_deref(), Some("Password needs to be at least 10 characters long."), "Talk's words win");
        let body = br#"{"ocs":{"meta":{"status":"failure","statuscode":404,"message":"Not found"},"data":[]}}"#;
        assert_eq!(error_message(body).as_deref(), Some("Not found"));
        assert_eq!(error_message(b"<html>"), None);
        let body = br#"{"ocs":{"meta":{"status":"failure","statuscode":400,"message":""},"data":{"error":"password","message":"Password needs to be set"}}}"#;
        assert_eq!(error_reason(body).as_deref(), Some("password"), "the reason beside Talk's words");
        assert_eq!(error_reason(br#"{"ocs":{"meta":{"status":"failure","statuscode":404,"message":"Not found"},"data":[]}}"#), None);
    }

    #[test]
    fn a_missing_endpoint_is_not_offered_and_a_missing_thing_is_gone() {
        // As Nextcloud 34 answers a user_status request with that app disabled.
        let missing = br#"{"ocs":{"meta":{"status":"failure","statuscode":998,"message":"Invalid query, please check the syntax."},"data":[]}}"#;
        assert!(matches!(refused("a status", reqwest::StatusCode::NOT_FOUND, missing), Error::NotOffered { what: "a status" }));
        // As the app answers an account that never set a status: there, but empty.
        let none = br#"{"ocs":{"meta":{"status":"failure","statuscode":404,"message":"No status for the current user"},"data":[]}}"#;
        assert_eq!(refused("a status", reqwest::StatusCode::NOT_FOUND, none).status(), Some(404));
        assert_eq!(refused("a status", reqwest::StatusCode::BAD_REQUEST, missing).status(), Some(400), "998 means missing only with 404");
    }

    #[test]
    fn envelope_reads_data() {
        let body = br#"{"ocs":{"meta":{"status":"ok","statuscode":200,"message":"OK"},"data":{"a":1}}}"#;
        let envelope: Envelope<serde_json::Value> = serde_json::from_slice(body).unwrap();
        assert_eq!(envelope.ocs.data["a"], 1);
    }
}
