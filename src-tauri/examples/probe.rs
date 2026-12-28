#[path = "common/reference.rs"]
mod unity;
fn main() {
    for p in std::env::args_os().skip(1) {
        let r = std::panic::catch_unwind(|| unity::read(std::path::Path::new(&p)));
        if let Ok(Ok(items)) = r {
            if !items.is_empty() {
                println!(
                    "{p:?} count={} json={} samples={:?}",
                    items.len(),
                    items
                        .iter()
                        .filter(|i| serde_json::from_slice::<serde_json::Value>(&i.1).is_ok())
                        .count(),
                    items
                        .iter()
                        .take(4)
                        .map(|(s, b)| (s, b.len()))
                        .collect::<Vec<_>>()
                );
                return;
            }
        }
    }
    std::process::exit(1)
}
