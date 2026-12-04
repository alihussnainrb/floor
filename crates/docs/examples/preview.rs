//! The docs on their own: `cargo run -p floor-docs --example preview`, then open
//! http://127.0.0.1:4100/docs. Pages come from the built site (`cd site/app && bun run build`,
//! or DOCS_SITE=<dir>); the Markdown and llms.txt are built in, so rebuild after editing a page.
//! For writing pages, `bun run dev` in site/app is quicker.

#[tokio::main]
async fn main() {
    let addr = std::env::var("DOCS_ADDR").unwrap_or_else(|_| "127.0.0.1:4100".into());
    let site = std::env::var("DOCS_SITE").unwrap_or_else(|_| "site/app/out".into());
    let listener = tokio::net::TcpListener::bind(&addr).await.expect("binding");
    println!("docs at http://{addr}/docs (site: {site})");
    axum::serve(listener, floor_docs::router::<()>(Some(site.into())))
        .await
        .expect("serving");
}
