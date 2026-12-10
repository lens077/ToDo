// End-to-end snapshot cost. Run: cargo run --release -p todo-core --example bench_snapshot
use std::time::Instant;
use todo_core::DesktopBackend;

fn main() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../");
    let repo = repo.canonicalize().unwrap();
    if !repo.join("TODO.md").exists() {
        println!("no TODO.md");
        return;
    }
    let mut backend = DesktopBackend::new(std::time::Duration::from_secs(2));
    let t = Instant::now();
    let first = backend.open_project(repo.to_str().unwrap()).unwrap();
    println!(
        "open_project cold: {:>8.3} ms tasks={}",
        t.elapsed().as_secs_f64() * 1000.0,
        first.tasks.len()
    );
    let n = 20;
    let t = Instant::now();
    for _ in 0..n {
        let _ = backend.snapshot().unwrap();
    }
    println!(
        "snapshot warm    : {:>8.3} ms/iter",
        t.elapsed().as_secs_f64() / n as f64 * 1000.0
    );
}
