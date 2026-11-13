//! Search (Photon) and routes (Valhalla), forwarded once the key was checked. Neither publishes
//! a port of its own; floord is the one door.

use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::data::Area;

const PASS_REQUEST: [header::HeaderName; 4] = [
    header::ACCEPT,
    header::ACCEPT_ENCODING,
    header::IF_NONE_MATCH,
    header::IF_MODIFIED_SINCE,
];
const PASS_RESPONSE: [header::HeaderName; 5] = [
    header::CONTENT_TYPE,
    header::CONTENT_ENCODING,
    header::CONTENT_LENGTH,
    header::ETAG,
    header::LAST_MODIFIED,
];

#[derive(Clone)]
pub struct Upstreams {
    pub valhalla: Option<String>,
    pub photon: Option<String>,
    pub client: reqwest::Client,
}

fn unreachable_part() -> Response {
    (
        StatusCode::BAD_GATEWAY,
        axum::Json(json!({
            "error": "upstream_unreachable",
            "message": "This part of the map is not answering right now. Try again shortly.",
        })),
    )
        .into_response()
}

fn not_here(what: &str) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        axum::Json(json!({
            "error": "not_configured",
            "message": format!("{what} is not set up on this server."),
        })),
    )
        .into_response()
}

impl Upstreams {
    pub fn new(valhalla: Option<String>, photon: Option<String>) -> Self {
        Self {
            valhalla: valhalla.map(|u| u.trim_end_matches('/').to_owned()),
            photon: photon.map(|u| u.trim_end_matches('/').to_owned()),
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
        }
    }

    async fn forward(
        &self,
        headers: &HeaderMap,
        method: reqwest::Method,
        target: String,
        body: Option<bytes::Bytes>,
        cache: Option<&str>,
    ) -> Response {
        let mut req = self.client.request(method, target);
        for h in &PASS_REQUEST {
            if let Some(v) = headers.get(h) {
                req = req.header(h, v);
            }
        }
        if let Some(b) = body {
            req = req.header(header::CONTENT_TYPE, "application/json").body(b);
        }
        let Ok(res) = req.send().await else {
            return unreachable_part();
        };
        let status = StatusCode::from_u16(res.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let mut out = HeaderMap::new();
        for h in &PASS_RESPONSE {
            if let Some(v) = res.headers().get(h) {
                out.insert(h.clone(), v.clone());
            }
        }
        let cache_control = match cache {
            Some(c) if status.as_u16() < 400 => c,
            _ => "no-store",
        };
        out.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_str(cache_control).unwrap_or(HeaderValue::from_static("no-store")),
        );
        let Ok(body) = res.bytes().await else {
            return unreachable_part();
        };
        (status, out, Body::from(body)).into_response()
    }

    /// `GET /v1/photon/{api|reverse}`: only Photon's own parameters, search kept inside the
    /// map data's area.
    pub async fn search(
        &self,
        headers: &HeaderMap,
        endpoint: &str,
        query: &[(String, String)],
        area: &Area,
    ) -> Response {
        let Some(base) = &self.photon else {
            return not_here("Search");
        };
        let qs = {
            let mut q = url::form_urlencoded::Serializer::new(String::new());
            let mut limit = None;
            let mut bbox = None;
            for (k, v) in query {
                match k.as_str() {
                    "limit" => limit = v.parse::<u32>().ok().filter(|n| (1..=20).contains(n)),
                    "bbox" => bbox = Some(v.clone()),
                    "q"
                    | "lat"
                    | "lon"
                    | "lang"
                    | "osm_tag"
                    | "layer"
                    | "location_bias_scale"
                    | "zoom"
                    | "radius" => {
                        q.append_pair(k, v);
                    }
                    _ => {}
                }
            }
            if endpoint == "api" && area.bbox != [0.0; 4] {
                q.append_pair(
                    "bbox",
                    &clamp_bbox(bbox.as_deref().unwrap_or(""), area.bbox),
                );
            }
            q.append_pair("limit", &limit.unwrap_or(10).to_string());
            q.finish()
        };
        self.forward(
            headers,
            reqwest::Method::GET,
            format!("{base}/{endpoint}?{qs}"),
            None,
            Some("private, max-age=60"),
        )
        .await
    }

    /// `POST /v1/valhalla/{action}`, or `GET /v1/valhalla/status`.
    pub async fn route(
        &self,
        headers: &HeaderMap,
        action: &str,
        body: Option<bytes::Bytes>,
    ) -> Response {
        let Some(base) = &self.valhalla else {
            return not_here("Routing");
        };
        let (method, body) = if action == "status" {
            (reqwest::Method::GET, None)
        } else {
            (reqwest::Method::POST, body)
        };
        self.forward(headers, method, format!("{base}/{action}"), body, None)
            .await
    }

    /// Whether search and routes answer, for the status page.
    pub async fn up(&self) -> (Option<bool>, Option<bool>) {
        let check = |url: Option<String>| {
            let client = self.client.clone();
            async move {
                let url = url?;
                Some(matches!(
                    client.get(url).timeout(Duration::from_secs(2)).send().await,
                    Ok(r) if r.status().as_u16() < 500
                ))
            }
        };
        tokio::join!(
            check(self.valhalla.as_ref().map(|b| format!("{b}/status"))),
            check(
                self.photon
                    .as_ref()
                    .map(|b| format!("{b}/api?q=islamabad&limit=1"))
            ),
        )
    }
}

/// The asked box, kept inside the area; the area itself when nothing sensible is asked.
pub fn clamp_bbox(asked: &str, area: [f64; 4]) -> String {
    let parts: Vec<f64> = asked
        .split(',')
        .filter_map(|p| p.trim().parse().ok())
        .collect();
    let mut out = area;
    if parts.len() == 4 {
        out = [
            parts[0].max(area[0]),
            parts[1].max(area[1]),
            parts[2].min(area[2]),
            parts[3].min(area[3]),
        ];
        if out[0] >= out[2] || out[1] >= out[3] {
            out = area;
        }
    }
    out.map(|f| f.to_string()).join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_stays_in_the_area() {
        let pk = [60.8, 23.6, 77.8, 37.1];
        assert_eq!(clamp_bbox("", pk), "60.8,23.6,77.8,37.1");
        assert_eq!(clamp_bbox("72,33,74,34", pk), "72,33,74,34");
        assert_eq!(clamp_bbox("50,33,74,40", pk), "60.8,33,74,37.1");
        assert_eq!(clamp_bbox("0,0,1,1", pk), "60.8,23.6,77.8,37.1");
    }
}
