//! A route with `stream:` answers as server-sent events: the head goes out at once, then the
//! events from the config, one `interval` apart. A client that hangs up stops the stream.

use std::convert::Infallible;

use axum::body::{Body, Bytes};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use kaanal_core::{EventConfig, StreamConfig};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

/// **Private.** One event as the wire text: `event:`, `id:`, a `data:` line per line of the
/// payload, then a blank line. A string is sent as written, anything else as one line of JSON.
pub(super) fn frame(e: &EventConfig) -> String {
    let mut out = String::new();
    if let Some(name) = &e.event {
        out.push_str("event: ");
        out.push_str(name);
        out.push('\n');
    }
    if let Some(id) = &e.id {
        out.push_str("id: ");
        out.push_str(id);
        out.push('\n');
    }
    let text = match &e.data {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    // `str::lines` drops a final empty line, so `"a\n"` is one line; an empty payload is one empty line
    let mut any = false;
    for line in text.lines() {
        any = true;
        out.push_str("data: ");
        out.push_str(line);
        out.push('\n');
    }
    if !any {
        out.push_str("data: \n");
    }
    out.push('\n');
    out
}

/// **Private.** The response: `200 text/event-stream`, no caching, and the events sent from a
/// task that ends with the list, or as soon as the client is gone.
pub(super) fn response(cfg: &StreamConfig, head_only: bool, trace: &str) -> Response {
    let body = if head_only {
        Body::empty()
    } else {
        let frames: Vec<Bytes> = cfg.events.iter().map(|e| Bytes::from(frame(e))).collect();
        let (gap, times) = (cfg.gap(), cfg.times());
        let (tx, rx) = mpsc::channel::<Result<Bytes, Infallible>>(1);
        tokio::spawn(async move {
            let mut first = true;
            for _ in 0..times {
                for f in &frames {
                    if !first && !gap.is_zero() {
                        tokio::time::sleep(gap).await;
                    }
                    first = false;
                    if tx.send(Ok(f.clone())).await.is_err() {
                        return;
                    }
                }
            }
        });
        Body::from_stream(ReceiverStream::new(rx))
    };
    let mut resp = Response::new(body);
    *resp.status_mut() = StatusCode::OK;
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    // a proxy in front (nginx) would otherwise hold the events back to fill a buffer
    h.insert("x-accel-buffering", HeaderValue::from_static("no"));
    if let Ok(v) = HeaderValue::from_str(trace) {
        h.insert("x-kaanal-trace", v);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ev(event: Option<&str>, id: Option<&str>, data: &Value) -> EventConfig {
        serde_json::from_value(json!({ "event": event, "id": id, "data": data })).unwrap()
    }

    #[test]
    fn a_json_payload_is_one_data_line() {
        let f = frame(&ev(Some("price"), None, &json!({ "p": 1.5 })));
        assert_eq!(f, "event: price\ndata: {\"p\":1.5}\n\n");
    }

    #[test]
    fn a_string_with_lines_becomes_several_data_lines() {
        assert_eq!(
            frame(&ev(None, Some("7"), &json!("a\nb"))),
            "id: 7\ndata: a\ndata: b\n\n"
        );
    }

    #[test]
    fn an_empty_string_is_an_empty_data_line() {
        assert_eq!(frame(&ev(None, None, &json!(""))), "data: \n\n");
    }

    #[test]
    fn a_number_is_sent_as_json() {
        assert_eq!(frame(&ev(None, None, &json!(3))), "data: 3\n\n");
    }
}
