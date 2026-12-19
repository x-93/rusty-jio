use jio_rothschild::generate_signed_batch;

fn main() {
    let count = std::env::args()
        .nth(1)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(10);
    match generate_signed_batch(count) {
        Ok(batch) => println!("rothschild generated {} signed transactions", batch.len()),
        Err(err) => {
            eprintln!("rothschild error: {err}");
            std::process::exit(1);
        }
    }
}
