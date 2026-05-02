use anyhow::{anyhow, Result};
use clap::Parser;
use rdbtools::{
    DiffCallback, Escape, Filter, JsonCallback, KeyValsOnlyCallback, KeysOnlyCallback,
    ProtocolCallback, RdbCallback, RdbParser,
};
use regex::bytes::Regex;
use std::fs::File;
use std::io::{self, BufWriter, Write};

#[derive(Parser, Debug)]
#[command(
    name = "rdb",
    about = "Parse a Redis RDB dump",
    long_about = "Parse a Redis RDB dump file and emit JSON, diff, protocol, or keys output. Compatible with redis-rdb-tools."
)]
struct Args {
    /// Command: json, diff, justkeys, justkeyvals, memory, protocol
    #[arg(short = 'c', long = "command")]
    command: String,

    /// Output file (default stdout)
    #[arg(short = 'f', long = "file")]
    output: Option<String>,

    /// Database number (repeatable)
    #[arg(short = 'n', long = "db")]
    dbs: Vec<u32>,

    /// Keys to include (regex)
    #[arg(short = 'k', long = "key")]
    keys: Option<String>,

    /// Keys to exclude (regex)
    #[arg(short = 'o', long = "not-key")]
    not_keys: Option<String>,

    /// Type filter (string|hash|set|sortedset|list)
    #[arg(short = 't', long = "type")]
    types: Vec<String>,

    /// (memory) limit to keys >= N bytes
    #[arg(short = 'b', long = "bytes")]
    bytes: Option<u64>,

    /// (memory) top-N keys
    #[arg(short = 'l', long = "largest")]
    largest: Option<u64>,

    /// String escape: raw, print, utf8, base64
    #[arg(short = 'e', long = "escape")]
    escape: Option<String>,

    /// Drop expiry from keys (protocol command)
    #[arg(short = 'x', long = "no-expire", default_value_t = false, conflicts_with = "amend_expire")]
    no_expire: bool,

    /// Amend expiry by N seconds (protocol command)
    #[arg(short = 'a', long = "amend-expire", default_value_t = 0)]
    amend_expire: i64,

    /// RDB dump file
    dump_file: String,
}

const VALID_TYPES: &[&str] = &["hash", "set", "string", "list", "sortedset"];

fn main() -> Result<()> {
    let args = Args::parse();

    let escape = match args.escape.as_deref() {
        None => None,
        Some(s) => Some(Escape::parse(s).ok_or_else(|| anyhow!("invalid escape mode {}", s))?),
    };

    let mut filter = Filter::default();
    if !args.dbs.is_empty() {
        filter.dbs = Some(args.dbs.clone());
    }
    if let Some(ref k) = args.keys {
        filter.keys = Some(Regex::new(k)?);
    }
    if let Some(ref nk) = args.not_keys {
        filter.not_keys = Some(Regex::new(nk)?);
    }
    if !args.types.is_empty() {
        for t in &args.types {
            if !VALID_TYPES.contains(&t.as_str()) {
                return Err(anyhow!("invalid type {}; expected {}", t, VALID_TYPES.join(", ")));
            }
        }
        filter.types = Some(args.types.clone());
    }
    let _ = (args.bytes, args.largest); // memory cmd not implemented

    if let Some(ref path) = args.output {
        let mut buf = BufWriter::new(File::create(path)?);
        dispatch(&args, &filter, escape, &mut buf)?;
        buf.flush()?;
    } else {
        let stdout = io::stdout();
        let mut buf = BufWriter::new(stdout.lock());
        dispatch(&args, &filter, escape, &mut buf)?;
        buf.flush()?;
    }
    Ok(())
}

fn dispatch(
    args: &Args,
    filter: &Filter,
    escape: Option<Escape>,
    out: &mut dyn Write,
) -> Result<()> {
    let dump = &args.dump_file;
    match args.command.as_str() {
        "json" => run(JsonCallback::new(out, escape), clone_filter(filter), dump),
        "diff" => run(DiffCallback::new(out, escape), clone_filter(filter), dump),
        "justkeys" => run(KeysOnlyCallback::new(out, escape), clone_filter(filter), dump),
        "justkeyvals" => run(KeyValsOnlyCallback::new(out, escape), clone_filter(filter), dump),
        "protocol" => {
            let cb = ProtocolCallback::new(out, escape, !args.no_expire, args.amend_expire);
            run(cb, clone_filter(filter), dump)
        }
        "memory" => Err(anyhow!("memory command not implemented in this Rust port")),
        c => Err(anyhow!("invalid command {}", c)),
    }
}

fn clone_filter(f: &Filter) -> Filter {
    Filter {
        dbs: f.dbs.clone(),
        keys: f.keys.clone(),
        not_keys: f.not_keys.clone(),
        types: f.types.clone(),
    }
}

fn run<C: RdbCallback>(cb: C, filter: Filter, dump: &str) -> Result<()> {
    let mut p = RdbParser::with_filter(cb, filter);
    p.parse_path(dump)?;
    Ok(())
}
