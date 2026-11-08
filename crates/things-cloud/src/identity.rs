//! Client identity sent with every request.
//!
//! Things Cloud only talks to Cultured Code's own apps, so like
//! things3-cloud we present ourselves as Things for Mac. These values come
//! from things3-cloud `src/client.rs` (v0.10.1). If Cultured Code starts
//! rejecting them, this is the one place to update.

pub const BASE_URL: &str = "https://cloud.culturedcode.com/version/1";
pub const USER_AGENT: &str = "ThingsMac/32209501";
/// base64 of `{"dm":"Mac14,2","lr":"US","nf":true,"nk":true,"nn":"ThingsMac","nv":"32209501","on":"macOS","ov":"26.3.0","pl":"en-US","ul":"en-Latn-US"}`
pub const CLIENT_INFO: &str = "eyJkbSI6Ik1hYzE0LDIiLCJsciI6IlVTIiwibmYiOnRydWUsIm5rIjp0cnVlLCJubiI6IlRoaW5nc01hYyIsIm52IjoiMzIyMDk1MDEiLCJvbiI6Im1hY09TIiwib3YiOiIyNi4zLjAiLCJwbCI6ImVuLVVTIiwidWwiOiJlbi1MYXRuLVVTIn0=";
pub const APP_ID: &str = "com.culturedcode.ThingsMac";
pub const SCHEMA: &str = "301";
#[cfg(feature = "writes")]
pub const WRITE_PUSH_PRIORITY: &str = "10";
