use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use dupin_broker::{Method, Request, Scope};
use dupin_extension_http as http;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Op, bounded};
use crate::Session;
use crate::services::Failure;

const MAX_URL_BYTES: usize = 8 * 1024;
const MAX_HEADERS: usize = 64;
const MAX_HEADER_BYTES: usize = 8 * 1024;
const MAX_BODY_BYTES: usize = 1024 * 1024;
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fetch {
    url: String,
    #[serde(default = "get")]
    method: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    body: Option<String>,
}

fn get() -> String {
    "GET".into()
}

impl Session {
    pub(super) fn http(&self, op: &Op<'_>) -> Result<Value, Failure> {
        match op.method {
            "fetch" => self.fetch(op.decode()?, op),
            _ => Err(op.unknown()),
        }
    }

    fn fetch(&self, args: Fetch, op: &Op<'_>) -> Result<Value, Failure> {
        let asker = op.asker;
        bounded(&args.url, "url", MAX_URL_BYTES)?;
        let method = match args.method.to_ascii_uppercase().as_str() {
            "GET" => (Method::Get, http::Method::Get),
            "HEAD" => (Method::Head, http::Method::Head),
            "POST" => (Method::Post, http::Method::Post),
            "PUT" => (Method::Put, http::Method::Put),
            "PATCH" => (Method::Patch, http::Method::Patch),
            "DELETE" => (Method::Delete, http::Method::Delete),
            _ => {
                return Err(Failure::invalid(format!(
                    "`{}` isn't a supported method",
                    args.method
                )));
            }
        };
        if args.headers.len() > MAX_HEADERS {
            return Err(Failure::invalid(format!("at most {MAX_HEADERS} headers")));
        }
        let header_bytes: usize = args
            .headers
            .iter()
            .map(|(name, value)| name.len() + value.len())
            .sum();
        if header_bytes > MAX_HEADER_BYTES {
            return Err(Failure::invalid(format!(
                "headers are at most {MAX_HEADER_BYTES} bytes"
            )));
        }
        if let Some(body) = &args.body {
            bounded(body, "body", MAX_BODY_BYTES)?;
        }
        let permit = self.permit(
            &Request::Http {
                url: args.url.clone(),
                method: method.0,
            },
            asker,
        )?;
        let Scope::Http { origin, methods } = permit.scope() else {
            return Err(Failure::new("failed", "the permit doesn't name an origin"));
        };
        let origin = http::Origin::parse(&origin.to_string()).map_err(Failure::invalid)?;
        let methods = methods
            .iter()
            .filter_map(|method| http::Method::parse(method.as_str()).ok())
            .collect();
        let scope = http::HttpScope::new(vec![http::HttpRule { origin, methods }]);
        let request = http::Request {
            method: method.1,
            url: args.url,
            headers: args.headers.into_iter().collect(),
            body: args.body.map(String::into_bytes),
        };
        let cancel = http::CancelToken::new();
        let response = with_cancel(&cancel, op.deadline, asker.ended, || {
            self.bridge.services.http.fetch(request, &scope, &cancel)
        })
        .map_err(|error| Failure::new(error.code(), error.to_string()))?;
        self.release(&permit, asker)?;
        let truncated = response.body.len() > MAX_RESPONSE_BYTES;
        let mut body = response.body;
        body.truncate(MAX_RESPONSE_BYTES);
        let body = body.trim_prefix(b"\xef\xbb\xbf");
        let headers: BTreeMap<_, _> = response.headers.into_iter().collect();
        Ok(json!({
            "status": response.status,
            "url": response.url,
            "redirected": response.redirected,
            "headers": headers,
            "body": String::from_utf8_lossy(body),
            "truncated": truncated,
        }))
    }
}

fn with_cancel<T>(
    cancel: &http::CancelToken,
    deadline: Instant,
    cancelled: &AtomicBool,
    fetch: impl FnOnce() -> T,
) -> T {
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                if cancelled.load(Ordering::Relaxed) || Instant::now() >= deadline {
                    cancel.cancel();
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let result = fetch();
        done.store(true, Ordering::Relaxed);
        result
    })
}
