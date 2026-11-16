//! An example Floor worker: HTTP routes that use the project's KV, config, realtime and queues,
//! a job handler, and two routes that hit the limits on purpose (`/spin`, `/grow`).

use floor::worker::http::{Request, Response};
use floor::worker::jobs::Job;
use floor::worker::{config, kv, log, queue, realtime};

struct Hello;

impl floor::worker::http::Handler for Hello {
    fn handle(req: Request) -> Response {
        log::info(&format!("{} {}", req.method, req.path));
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/") => {
                let greeting = config::get("GREETING").unwrap_or_else(|| "Hello".into());
                Response::text(
                    200,
                    format!("{greeting} from {}/{}", config::project(), config::worker()),
                )
            }
            ("GET", "/kv") => match kv::get(req.query_param("key").unwrap_or("")) {
                Ok(Some(v)) => Response::new(200, v),
                Ok(None) => Response::text(404, "no such key"),
                Err(e) => Response::text(500, e),
            },
            ("PUT" | "POST", "/kv") => match kv::set(req.query_param("key").unwrap_or(""), &req.body) {
                Ok(()) => Response::text(204, ""),
                Err(e) => Response::text(400, e),
            },
            ("GET", "/config") => match config::get(req.query_param("name").unwrap_or("")) {
                Some(v) => Response::text(200, v),
                None => Response::text(404, "not set"),
            },
            ("POST", "/publish") => {
                let channel = req.query_param("channel").unwrap_or("app:hello");
                match realtime::publish(channel, &String::from_utf8_lossy(&req.body)) {
                    Ok(n) => Response::json(200, format!("{{\"listeners\":{n}}}")),
                    Err(e) => Response::text(400, e),
                }
            }
            ("POST", "/enqueue") => {
                let q = req.query_param("queue").unwrap_or("hello");
                match queue::enqueue(q, &String::from_utf8_lossy(&req.body)) {
                    Ok(id) => Response::json(202, format!("{{\"job\":\"{id}\"}}")),
                    Err(e) => Response::text(400, e),
                }
            }
            ("GET", "/fetch") => {
                let url = req.query_param("url").unwrap_or("");
                match floor::worker::http::fetch("GET", url, &[], &[]) {
                    Ok(r) => Response::text(200, format!("upstream answered {}", r.status)),
                    Err(e) => Response::text(502, e),
                }
            }
            ("GET", "/echo") => Response::json(
                200,
                format!(
                    "{{\"query\":{:?},\"host\":{:?},\"forwarded_for\":{:?}}}",
                    req.query,
                    req.header("host").unwrap_or(""),
                    req.header("x-forwarded-for").unwrap_or("")
                ),
            ),
            ("GET", "/print") => {
                println!("to standard output");
                eprintln!("to standard error");
                Response::text(200, "printed")
            }
            ("GET", "/spin") => {
                let mut n: u64 = 0;
                loop {
                    n = std::hint::black_box(n.wrapping_add(1));
                }
            }
            ("GET", "/grow") => {
                let mut chunks: Vec<Vec<u8>> = Vec::new();
                loop {
                    chunks.push(vec![1u8; 4 * 1024 * 1024]);
                    std::hint::black_box(&chunks);
                }
            }
            ("GET", "/panic") => panic!("asked to panic"),
            _ => Response::text(404, "not found"),
        }
    }
}

floor::http_handler!(Hello);

struct Jobs;

impl floor::worker::jobs::Guest for Jobs {
    fn handle(job: Job) -> Result<(), String> {
        log::info(&format!("job {} attempt {}: {}", job.id, job.attempt, job.payload));
        if job.payload.contains("fail") {
            return Err(format!("payload asked to fail (attempt {})", job.attempt));
        }
        kv::set("hello:last-job", &job.payload)?;
        Ok(())
    }
}

floor::export_jobs!(Jobs);
