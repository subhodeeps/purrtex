#[macro_use]
mod util;
mod claude;
mod kitty;
mod math;
mod scan;
mod wrap;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(wrap::wrap(&args));
}
