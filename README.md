# YGOPro script engine (Rust port)

A Rust port of the EDOPro fork of [YGOPro core](https://github.com/edo9300/ygopro-core): the Yu-Gi-Oh! duel engine, made of a state machine and a Lua card-script processor. It can be built independently of YGOPro clients and used to power server technologies.

The original C++ sources have been removed (they remain in git history).

## Status

**The port is unfinished and is not a drop-in replacement.** When a duel reaches something the port does not model, whether an unported effect shape or a script function that is not ported yet, the engine stops the duel instead of guessing:

- `Duel::try_process` and `Duel::next` return an `Unsupported` error.
- `Duel::process` panics.
- The wasm shim logs an error and reports the duel as finished (`OCGX_Next` returns the reason).

Some unported paths inside otherwise supported features fail differently: they `assert!` (a panic) or raise a Lua script error.

In the last full-corpus audit every one of the 13,647 audited cards (official and GOAT) played (`crates/ocg-harness/golden/audit.txt`). Each card was played on its own, so combinations of cards can still be refused.

| Document | Contents |
|---|---|
| [`PORT_STATUS.md`](PORT_STATUS.md) | What is ported and what is not, slice by slice, and the fork extensions |
| [`docs/RUST_PORT.md`](docs/RUST_PORT.md) | Workspace layout, build, tests, the effect-support gate |
| [`docs/MIGRATION.md`](docs/MIGRATION.md) | Moving a client from the C API to the Rust core |
| [`docs/VERIFICATION.md`](docs/VERIFICATION.md) | Memory-safety and benchmark runs (largely historical) |
| [`RUST_PORT_PLAN.md`](RUST_PORT_PLAN.md) | The original plan (historical) |

## Layout

| Path | Contents |
|---|---|
| `crates/ocgcore` | The Rust core: processor, effects, chains, Lua bridge |
| `crates/ocgcore-wasm` | The C ABI (`OCG_*` / `OCGX_*`) as a wasm module |
| `crates/ocg-harness` | Card corpus, seeded random player, golden transcripts, `duelbench` |
| `lua/` | Lua 5.4 submodule, compiled as C by `crates/ocgcore/build.rs` |
| `fuzz/` | Fuzz target for the save-record decoder ([`fuzz/README.md`](fuzz/README.md)) |
| `scripts/` | wasm build and test scripts |
| `tools/` | Corpus fetcher, code generators, Valgrind suppressions |

## Building and testing

You need a Rust toolchain and a C compiler. The repository has a [devenv](https://devenv.sh) setup (`devenv shell`, or direnv) that provides a nightly Rust toolchain, Emscripten, Valgrind and `cargo-fuzz`.

```sh
git clone --recurse-submodules <repo>    # or, in a checkout: git submodule update --init lua/src
bash tools/fetch_corpus.sh               # card scripts and database, into corpus/
cargo build --release --workspace
cargo test --release --workspace
```

To check that a change did not alter duel behaviour, compare against the recorded transcripts ([`golden/README.md`](crates/ocg-harness/golden/README.md)):

```sh
cargo build --release -p ocg-harness --bin duelbench
target/release/duelbench golden check
```

### WebAssembly

Both builds are set up to run inside `devenv shell`. `build-wasm.sh` needs a nightly Rust with `rust-src`, and `emcc` on `PATH`. The freestanding script also fetches wasi-libc with `nix`, unless `WASI_LIBC` and `WASI_LIBC_DEV` are set.

```sh
scripts/build-wasm.sh build          # wasm32-unknown-emscripten (.js + .wasm); "test" runs the tests
scripts/build-wasm-freestanding.sh   # one wasm32-unknown-unknown module with no imports
```

## Using the engine

This fork extends upstream's messages and queries, so it is not wire-compatible with cores that are not derived from it (see "Fork extensions" in [`PORT_STATUS.md`](PORT_STATUS.md)).

There are three interfaces to the same duel:

| Interface | Use it for |
|---|---|
| Typed: `Duel::next` / `Duel::answer` | Rust programs. Typed requests and responses; answers are checked. Recommended. |
| Bytes: `process` / `take_messages` / `respond` (cargo feature `byte-api`) | Hosts that read this fork's binary message format |
| C ABI: `crates/ocgcore-wasm` | A JS or other wasm-capable host; built only as a wasm module |

You supply a `Host`, which looks up card data and card scripts. In outline:

```rust
use ocgcore::api::Duel;
use ocgcore::protocol::Progress;

let mut duel = Duel::builder(host)      // `host` implements `ocgcore::api::Host`
    .seed([1, 2, 3, 4])                 // must not be all zero
    .flags(flags)                       // duel rules
    .card(card)                         // one `NewCard` per card
    .build()?;
duel.start();

loop {
    match duel.next()? {
        Progress::Prompt { events, request } => {
            // show `events`, then answer `request` with a `Response`
            duel.answer(&choose(&request))?;
        }
        Progress::Finished { events } => break,
    }
}
```

Saving and restoring a duel goes through `DuelRecord` (`duel.record()` and `Duel::restore`). See [`docs/MIGRATION.md`](docs/MIGRATION.md) for the details and the known behaviour differences from C++.

## C API

The C API is provided by `crates/ocgcore-wasm`, which builds to a wasm module; the workspace does not build or ship a native C library. Structs, callbacks and return codes follow upstream. The definitions are in [`src/lib.rs`](crates/ocgcore-wasm/src/lib.rs). Callbacks are function pointers (from JS, table slots made with `addFunction`). Returned buffers stay valid only until the next call on the same duel.

### Upstream functions

| Function | Purpose |
|---|---|
| `void OCG_GetVersion(int* major, int* minor)` | API version; either pointer may be null |
| `int OCG_CreateDuel(OCG_Duel* duel, const OCG_DuelOptions* options)` | Create a duel. Returns 0 on success, 1 for a null argument, 2 if the duel could not be built, 3 without a card reader, 4 without a script reader, 6 for an all-zero seed. The card reader and script reader are required and the seed must not be all zero |
| `void OCG_DestroyDuel(OCG_Duel duel)` | Free a duel |
| `void OCG_DuelNewCard(OCG_Duel duel, const OCG_NewCardInfo* info)` | Add a card |
| `void OCG_StartDuel(OCG_Duel duel)` | Start, once options and cards are loaded |
| `int OCG_DuelProcess(OCG_Duel duel)` | Run the duel: 0 ended, 1 awaiting a response, 2 continue |
| `void* OCG_DuelGetMessage(OCG_Duel duel, uint32_t* length)` | The messages produced since the last call |
| `void OCG_DuelSetResponse(OCG_Duel duel, const void* buffer, uint32_t length)` | Answer the pending prompt |
| `int OCG_LoadScript(OCG_Duel duel, const char* buffer, uint32_t length, const char* name)` | Load a Lua script: 1 on success, 0 on failure. The script reader calls this to hand over a card script |
| `uint32_t OCG_DuelQueryCount(OCG_Duel duel, uint8_t team, uint32_t loc)` | Number of cards in a location |
| `void* OCG_DuelQuery(OCG_Duel duel, uint32_t* length, const OCG_QueryInfo* info)` | Query one card; null if there is none |
| `void* OCG_DuelQueryLocation(OCG_Duel duel, uint32_t* length, const OCG_QueryInfo* info)` | Query every card in a location |
| `void* OCG_DuelQueryField(OCG_Duel duel, uint32_t* length)` | Query the state of the whole field |

### Fork extensions

| Function | Purpose |
|---|---|
| `OCG_DuelSetStatChangeHandler` | Callback for monster ATK/DEF changes |
| `OCG_DuelQueryPlayer`, `OCG_DuelQueryPlayerEx` | What a player can still summon or set this turn |
| `OCG_DuelQueryHandPlace` | The zones a hand card's command could use |
| `OCG_DuelQueryLastChance` | Which effects of a response window could not be activated in a later phase |
| `OCGX_Next`, `OCGX_Answer`, `OCGX_LastError` | The typed interface in a compact binary form (`ocgcore::protocol_wire`). Use this or the byte functions on a duel, not both |
| `OCGX_Record`, `OCGX_Restore` | Save and restore a duel |

`PORT_STATUS.md` ("Fork extensions") also lists the changes this fork makes to messages and queries.

## Message format and Lua API

- Message ids and other constants: `crates/ocgcore/src/types/constants.rs`. Message decoding: `crates/ocgcore/src/message/`. [YGOpen](https://github.com/DyXel/ygopen) documents the upstream message layouts.
- Lua functions available to card scripts: `crates/ocgcore/src/script/`; `names.rs` lists every upstream script function.

## License

MIT. See [LICENSE](LICENSE).

The port derives from the EDOPro fork of YGOPro core, which was
AGPL-3.0-or-later; the notices of the works it builds on (edo9300's engine,
Fluorohydride's core and the bundled Lua) are kept in [LICENSE](LICENSE).

Yu-Gi-Oh! is a trademark of Shueisha and Konami. This is not affiliated with or endorsed by Shueisha or Konami.
