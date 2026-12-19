use std::io::{self, BufReader, BufWriter, Write};

use counterparty_existence::rpc;

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let reader = BufReader::new(stdin.lock());
    if let Err(err) = rpc::serve(reader, &mut out) {
        let _ = writeln!(io::stderr(), "counterparty-existence: {err}");
        std::process::exit(1);
    }
}
