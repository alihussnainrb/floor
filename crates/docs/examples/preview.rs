//! The docs on their own, for writing them: `cargo run -p floor-docs --example preview`, then
//! open http://127.0.0.1:4100/docs. Rebuild after editing a page (they're built in).

#[tokio::main]
async fn main() {
    let addr = std::env::var("DOCS_ADDR").unwrap_or_else(|_| "127.0.0.1:4100".into());
    let listener = tokio::net::TcpListener::bind(&addr).await.expect("binding");
    println!("docs at http://{addr}/docs");
    axum::serve(listener, floor_docs::router::<()>())
        .await
        .expect("serving");
}
