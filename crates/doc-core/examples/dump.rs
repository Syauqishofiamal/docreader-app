//! Prints doc-core's JSON for a file: `cargo run -p doc-core --example dump -- <file>`
use std::path::Path;

fn main() {
    let Some(arg) = std::env::args().nth(1) else {
        eprintln!("usage: dump <file>");
        std::process::exit(64);
    };
    match doc_core::open_path(Path::new(&arg)) {
        Ok(r) => match serde_json::to_string_pretty(&r) {
            Ok(s) => println!("{s}"),
            Err(_) => std::process::exit(1),
        },
        Err(e) => {
            println!("{{\"error\":{{\"code\":\"{}\",\"message\":\"{}\"}}}}", e.code(), e.user_message());
        }
    }
}
