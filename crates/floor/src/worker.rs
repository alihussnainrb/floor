//! Floor workers in Rust (the `worker` feature; `worker-jobs` for queue jobs).
//!
//! A worker is a WASI 0.2 component built with `cargo build --release --target wasm32-wasip2`
//! and deployed with `floor deploy`. It depends on `floor` with `default-features = false,
//! features = ["worker"]`, serves HTTP through [`crate::http_handler!`], takes queue jobs
//! (and cron schedules) through `floor::export_jobs!` with `worker-jobs`, and uses its project
//! through [`kv`], [`config`], [`realtime`], [`queue`] and [`log`].
//!
//! ```ignore
//! use floor::worker::http::{Request, Response};
//!
//! struct Hello;
//! impl floor::worker::http::Handler for Hello {
//!     fn handle(req: Request) -> Response {
//!         floor::worker::log::info(&format!("{} {}", req.method, req.path));
//!         Response::text(200, format!("hello from {}", floor::worker::config::project()))
//!     }
//! }
//! floor::http_handler!(Hello);
//! ```

pub use wasip2;
#[doc(hidden)]
pub use wit_bindgen;

#[cfg(not(feature = "worker-jobs"))]
#[doc(hidden)]
pub mod bindings {
    wit_bindgen::generate!({
        world: "imports",
        path: "wit",
        generate_all,
    });
}

#[cfg(feature = "worker-jobs")]
#[doc(hidden)]
pub mod bindings {
    wit_bindgen::generate!({
        world: "job-worker",
        path: "wit",
        generate_all,
        pub_export_macro: true,
        export_macro_name: "export_jobs",
        default_bindings_module: "floor::worker::bindings",
    });
}

#[cfg(feature = "worker-jobs")]
pub use bindings::export_jobs;

use bindings::inlights::floor as wit;

/// The worker's log (`floor workers logs`). Standard output and error land there too.
pub mod log {
    use super::wit::log::{Level, write};

    pub fn debug(message: &str) {
        write(Level::Debug, message);
    }
    pub fn info(message: &str) {
        write(Level::Info, message);
    }
    pub fn warn(message: &str) {
        write(Level::Warn, message);
    }
    pub fn error(message: &str) {
        write(Level::Error, message);
    }
}

/// The project's durable key-value namespace.
pub mod kv {
    use super::wit::kv;

    pub fn get(key: &str) -> Result<Option<Vec<u8>>, String> {
        kv::get(key)
    }
    pub fn get_string(key: &str) -> Result<Option<String>, String> {
        Ok(kv::get(key)?.map(|v| String::from_utf8_lossy(&v).into_owned()))
    }
    pub fn set(key: &str, value: impl AsRef<[u8]>) -> Result<(), String> {
        kv::set(key, value.as_ref(), None)
    }
    /// Delete the key after `ttl_secs`.
    pub fn set_with_ttl(key: &str, value: impl AsRef<[u8]>, ttl_secs: u64) -> Result<(), String> {
        kv::set(key, value.as_ref(), Some(ttl_secs))
    }
    pub fn delete(key: &str) -> Result<(), String> {
        kv::delete(key)
    }
    pub fn keys(prefix: &str, limit: u32) -> Result<Vec<String>, String> {
        kv::keys(prefix, limit)
    }
}

/// The worker's variables and the project's secrets.
pub mod config {
    pub use super::wit::config::{get, project, worker};
}

/// Publish to the project's realtime `app:` channels.
pub mod realtime {
    /// `channel` is `app:<name>`; `json` the message. Returns how many listeners got it.
    pub fn publish(channel: &str, json: &str) -> Result<u32, String> {
        super::wit::realtime::publish(channel, json)
    }
}

/// The project's job queues.
pub mod queue {
    /// Returns the job id.
    pub fn enqueue(queue: &str, json: &str) -> Result<String, String> {
        super::wit::queue::enqueue(queue, json, None)
    }
    pub fn enqueue_in(queue: &str, json: &str, delay_secs: u64) -> Result<String, String> {
        super::wit::queue::enqueue(queue, json, Some(delay_secs))
    }
}

/// Jobs from the worker's queue: implement `Guest` and call `floor::export_jobs!(MyJobs)`.
#[cfg(feature = "worker-jobs")]
pub mod jobs {
    pub use super::bindings::exports::inlights::floor::jobs::{Guest, Job};
}

/// A simple HTTP model on top of `wasi:http`: the whole request body in, the whole response
/// body out.
pub mod http {
    use wasip2::http::types::{
        Fields, IncomingRequest, Method, OutgoingBody, OutgoingResponse, ResponseOutparam,
    };
    use wasip2::io::streams::StreamError;

    pub struct Request {
        pub method: String,
        /// The hostname (and port) the request was for. WASI passes it as the authority, not
        /// as a `host` header.
        pub host: String,
        /// Without the query.
        pub path: String,
        /// Without the `?`; empty for none.
        pub query: String,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
    }

    impl Request {
        pub fn header(&self, name: &str) -> Option<&str> {
            if name.eq_ignore_ascii_case("host") {
                return Some(self.host.as_str());
            }
            self.headers
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
        }

        /// A query parameter, not URL-decoded.
        pub fn query_param(&self, name: &str) -> Option<&str> {
            self.query
                .split('&')
                .filter_map(|p| p.split_once('=').or(Some((p, ""))))
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v)
        }
    }

    pub struct Response {
        pub status: u16,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
    }

    impl Response {
        pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
            Self {
                status,
                headers: vec![],
                body: body.into(),
            }
        }
        pub fn text(status: u16, body: impl Into<String>) -> Self {
            Self::new(status, body.into()).header("content-type", "text/plain; charset=utf-8")
        }
        pub fn json(status: u16, body: impl Into<String>) -> Self {
            Self::new(status, body.into()).header("content-type", "application/json")
        }
        pub fn header(mut self, name: &str, value: &str) -> Self {
            self.headers.push((name.to_owned(), value.to_owned()));
            self
        }
    }

    pub trait Handler {
        fn handle(req: Request) -> Response;
    }

    fn method_name(m: Method) -> String {
        match m {
            Method::Get => "GET".into(),
            Method::Head => "HEAD".into(),
            Method::Post => "POST".into(),
            Method::Put => "PUT".into(),
            Method::Delete => "DELETE".into(),
            Method::Connect => "CONNECT".into(),
            Method::Options => "OPTIONS".into(),
            Method::Trace => "TRACE".into(),
            Method::Patch => "PATCH".into(),
            Method::Other(s) => s,
        }
    }

    fn read_all(stream: wasip2::io::streams::InputStream) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            match stream.blocking_read(64 * 1024) {
                Ok(chunk) => out.extend_from_slice(&chunk),
                Err(StreamError::Closed) | Err(_) => break,
            }
        }
        out
    }

    /// Call another service: `fetch("POST", "https://api.example.com/x", &[("content-type",
    /// "application/json")], body)`. Floor may refuse private addresses.
    pub fn fetch(
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<Response, String> {
        use wasip2::http::outgoing_handler;
        use wasip2::http::types::{OutgoingRequest, Scheme};

        let (scheme, rest) = url
            .split_once("://")
            .ok_or_else(|| format!("{url:?} is not an absolute URL"))?;
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let fields: Vec<(String, Vec<u8>)> = headers
            .iter()
            .map(|(n, v)| (n.to_ascii_lowercase(), v.as_bytes().to_vec()))
            .collect();
        let req = OutgoingRequest::new(Fields::from_list(&fields).map_err(|e| format!("{e:?}"))?);
        let method = match method.to_ascii_uppercase().as_str() {
            "GET" => Method::Get,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "DELETE" => Method::Delete,
            "PATCH" => Method::Patch,
            "HEAD" => Method::Head,
            "OPTIONS" => Method::Options,
            other => Method::Other(other.to_owned()),
        };
        req.set_method(&method).map_err(|_| "bad method")?;
        req.set_scheme(Some(&match scheme {
            "http" => Scheme::Http,
            "https" => Scheme::Https,
            other => Scheme::Other(other.to_owned()),
        }))
        .map_err(|_| "bad scheme")?;
        req.set_authority(Some(authority)).map_err(|_| "bad host")?;
        req.set_path_with_query(Some(path))
            .map_err(|_| "bad path")?;
        let out_body = req.body().map_err(|_| "request body")?;
        {
            let stream = out_body.write().map_err(|_| "request stream")?;
            for chunk in body.chunks(4096) {
                stream
                    .blocking_write_and_flush(chunk)
                    .map_err(|e| format!("writing the request: {e:?}"))?;
            }
        }
        OutgoingBody::finish(out_body, None).map_err(|e| format!("{e:?}"))?;
        let pending = outgoing_handler::handle(req, None).map_err(|e| format!("{e:?}"))?;
        pending.subscribe().block();
        let resp = pending
            .get()
            .ok_or("no response")?
            .map_err(|_| "response taken twice")?
            .map_err(|e| format!("{e:?}"))?;
        let headers = resp
            .headers()
            .entries()
            .into_iter()
            .map(|(n, v)| (n, String::from_utf8_lossy(&v).into_owned()))
            .collect();
        let status = resp.status();
        let body = match resp.consume() {
            Ok(b) => match b.stream() {
                Ok(s) => read_all(s),
                Err(()) => Vec::new(),
            },
            Err(()) => Vec::new(),
        };
        Ok(Response {
            status,
            headers,
            body,
        })
    }

    #[doc(hidden)]
    pub fn serve<H: Handler>(request: IncomingRequest, out: ResponseOutparam) {
        let pq = request.path_with_query().unwrap_or_else(|| "/".into());
        let (path, query) = match pq.split_once('?') {
            Some((p, q)) => (p.to_owned(), q.to_owned()),
            None => (pq, String::new()),
        };
        let headers = request
            .headers()
            .entries()
            .into_iter()
            .map(|(n, v)| (n, String::from_utf8_lossy(&v).into_owned()))
            .collect();
        let body = match request.consume() {
            Ok(incoming) => match incoming.stream() {
                Ok(s) => read_all(s),
                Err(()) => Vec::new(),
            },
            Err(()) => Vec::new(),
        };
        let resp = H::handle(Request {
            host: request.authority().unwrap_or_default(),
            method: method_name(request.method()),
            path,
            query,
            headers,
            body,
        });

        let fields: Vec<(String, Vec<u8>)> = resp
            .headers
            .iter()
            .map(|(n, v)| (n.to_ascii_lowercase(), v.as_bytes().to_vec()))
            .collect();
        let headers = Fields::from_list(&fields).unwrap_or_else(|_| Fields::new());
        let outgoing = OutgoingResponse::new(headers);
        let _ = outgoing.set_status_code(resp.status);
        let body = outgoing.body().expect("response body");
        ResponseOutparam::set(out, Ok(outgoing));
        {
            let stream = body.write().expect("response stream");
            for chunk in resp.body.chunks(4096) {
                if stream.blocking_write_and_flush(chunk).is_err() {
                    break;
                }
            }
        }
        let _ = OutgoingBody::finish(body, None);
    }
}

/// Serve HTTP with a [`http::Handler`]: `floor::http_handler!(MyHandler);`
#[macro_export]
macro_rules! http_handler {
    ($handler:ty) => {
        struct __FloorHttp;
        impl $crate::worker::wasip2::exports::http::incoming_handler::Guest for __FloorHttp {
            fn handle(
                request: $crate::worker::wasip2::http::types::IncomingRequest,
                out: $crate::worker::wasip2::http::types::ResponseOutparam,
            ) {
                $crate::worker::http::serve::<$handler>(request, out)
            }
        }
        $crate::worker::wasip2::http::proxy::export!(__FloorHttp with_types_in $crate::worker::wasip2);
    };
}
