# rdb-rs

A Rust port of [redis-rdb-tools](https://github.com/sripathikrishnan/redis-rdb-tools): a fast, dependency-light parser for Redis RDB dump files with byte-for-byte output compatibility against the original Python implementation.

## Features

- **Parser** for RDB versions 1–9 covering every value type the Python tool supports: strings, lists, sets (hashtable + intset 16/32/64), hashes (hashtable + zipmap + ziplist), sorted sets (skiplist + zset2 + ziplist), quicklists, streams, and Redis Modules v2.
- **Pure-Rust LZF decompression** — no `liblzf` dependency.
- **Five output callbacks** matching the Python CLI:
  - `json` — JSON document, Python `json.dumps(ensure_ascii=True)` semantics.
  - `diff` — line-oriented diff format.
  - `protocol` — Redis RESP protocol (replayable with `redis-cli --pipe`).
  - `justkeys` — newline-separated key list.
  - `justkeyvals` — comma-separated key/value pairs.
- **Four string-escape modes**: `raw`, `print`, `utf8`, `base64`.
- **Filtering** by database number, key regex, exclusion regex, and data type.
- **CLI** with the same flags as the Python `rdb` command.

## Installation

```sh
git clone <this-repo>
cd rdb-rs
cargo build --release
# Binary: ./target/release/rdb
```

## Usage

```sh
# Dump as JSON
rdb -c json /var/redis/6379/dump.rdb

# RESP protocol (pipe back into Redis)
rdb -c protocol dump.rdb | redis-cli --pipe

# Filter by database and key pattern
rdb -c json -n 0 -k '^user:' dump.rdb

# Filter by type, base64-encode binary values
rdb -c json -t hash -t sortedset -e base64 dump.rdb

# Per-line diff
rdb -c diff -e print dump.rdb

# Just the keys
rdb -c justkeys dump.rdb

# Adjust expiry by +1h before emitting EXPIREAT (protocol command)
rdb -c protocol -a 3600 dump.rdb
```

### CLI flags

| Flag | Long | Description |
|---|---|---|
| `-c` | `--command` | `json`, `diff`, `justkeys`, `justkeyvals`, `protocol` |
| `-f` | `--file` | Output file (default: stdout) |
| `-n` | `--db` | Database number (repeatable) |
| `-k` | `--key` | Include keys matching regex |
| `-o` | `--not-key` | Exclude keys matching regex |
| `-t` | `--type` | Type filter: `string`, `hash`, `set`, `sortedset`, `list` (repeatable) |
| `-e` | `--escape` | `raw`, `print`, `utf8`, `base64` |
| `-x` | `--no-expire` | Strip expiry (protocol) |
| `-a` | `--amend-expire` | Add N seconds to expiry (protocol) |

## Library

```rust
use rdbtools::{JsonCallback, RdbParser};

let mut out = std::io::stdout();
let cb = JsonCallback::new(&mut out, None);
let mut parser = RdbParser::new(cb);
parser.parse_path("dump.rdb")?;
```

Implement the `RdbCallback` trait for custom processing — every callback method has a no-op default, so you only override what you need.

## Compatibility

Output is verified byte-for-byte against the Python reference for:
- Every escape mode (`raw`, `print`, `utf8`, `base64`)
- Every callback (`json`, `diff`, `protocol`, `justkeys`, `justkeyvals`)
- Every fixture in `tests/fixtures/` (28 RDB files covering RDB versions 3, 5, 6, 7, 8, 9)

The structural test suite mirrors `redis-rdb-tools/tests/parser_tests.py` 1-to-1.

### Limitations

- `memory` command (Redis-internal heap accounting) is not ported.
- Listpack opcodes ≥ 16 (RDB versions 10+) are not handled — neither is the Python source.
- Module callbacks do not tee raw bytes back into `end_module(buffer)`.

## Tests

```sh
cargo test
```

56 tests across three suites:
- `escape::tests` and `lzf::tests` — unit tests for the formatting/decompression primitives.
- `tests/golden.rs` — byte-for-byte assertions against verbatim Python output.
- `tests/structural.rs` — parsed-content assertions ported from `parser_tests.py`.

## Project layout

```
rdb-rs/
├── rdbtools/            # library crate
│   ├── src/
│   │   ├── parser.rs    # opcodes, length encoding, ziplist, intset, zipmap, quicklist, stream, module
│   │   ├── callbacks.rs # JSON / Diff / Protocol / KeysOnly / KeyValsOnly
│   │   ├── escape.rs    # raw / print / utf8 / base64 + Python-compatible json.dumps + str(float)
│   │   ├── lzf.rs       # pure-Rust LZF decompressor
│   │   ├── filter.rs    # db / key / type filtering
│   │   ├── value.rs     # RdbValue enum (Bytes | Int)
│   │   └── callback.rs  # RdbCallback trait
│   └── tests/
│       ├── golden.rs
│       └── structural.rs
├── rdb-cli/             # binary crate (`rdb`)
│   └── src/main.rs
└── tests/fixtures/      # *.rdb fixtures from redis-rdb-tools
```

## License

MIT — same spirit as the original `redis-rdb-tools` it ports.

## Acknowledgements

Format reverse-engineered from [Sripathi Krishnan's redis-rdb-tools](https://github.com/sripathikrishnan/redis-rdb-tools). All test fixtures are reused from that project.
