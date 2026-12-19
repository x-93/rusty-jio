use jio_simpa::run_simulation;

fn main() {
    let blocks = std::env::args()
        .nth(1)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(5);
    match run_simulation(blocks) {
        Ok(hashes) => println!("simpa mined {} blocks", hashes.len()),
        Err(err) => {
            eprintln!("simpa error: {err}");
            std::process::exit(1);
        }
    }
}
