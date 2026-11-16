//! Notes: a sample backend with Rust and TypeScript routes side by side. `api/notes/index.rs`
//! (Rust) writes notes and publishes each on the `notes` channel; `api/notes/summary.ts`
//! (TypeScript) reads the same table, and `api/notes/announce.ts` publishes on the same channel.

use floor::Type;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct Note {
    pub id: i64,
    pub text: String,
}

floor::app!();
