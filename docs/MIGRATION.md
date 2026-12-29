# Migrating a client from the C++ core to the Rust port

This maps the upstream C API (`OCG_*`, documented in the repository `README.md`) to the Rust
core in `crates/ocgcore`. The port is **not finished**: a duel that meets a rule the processor
does not model stops — `Duel::process` panics, or `try_process` / `Duel::next` return
`DuelError::Unsupported` / `EngineError::Unsupported` — instead of guessing. See
[`RUST_PORT.md`](RUST_PORT.md) for the gate and [`PORT_STATUS.md`](../PORT_STATUS.md) for what
is ported.

## Three ways to drive a duel

| API | Where | For |
|---|---|---|
| Typed protocol (`Duel::next` / `Duel::answer`) | `ocgcore::protocol` | Games written in Rust. Typed `Request`s and `Response`s, structured `Message`s. The recommended entry point. |
| Byte API (`process` / `take_messages` / `respond` / `advance`) | `ocgcore`, feature `byte-api` | Wire-compatible replacement for the C loop: the same framed messages the C++ core produced — for this fork's core, which carries extensions over upstream ygopro-core. The harness and the C ABI shim use it. |
| C ABI (`crates/ocgcore-wasm`) | the wasm shim | The `OCG_*` function names for a JS or other wasm-capable host: the crate is built as an Emscripten module (wasm32-unknown-emscripten), so there is no native C library to link against. |

Enable the byte API with the `byte-api` cargo feature; it is off by default.

"Wire-compatible" means compatible with the C++ core *of this fork*: it adds things upstream
ygopro-core does not have (a player query, summon type and summoner on the summon messages,
`MSG_BATTLE_STEP`, hand place and `MSG_NO_CANDIDATE` reporting, save/restore). A client that
compares against the upstream core's output must allow for those; the list is
["Fork extensions" in `PORT_STATUS.md`](../PORT_STATUS.md#fork-extensions-md-fork-of-ocgcore).

## Creating a duel

| C++ | Rust |
|---|---|
| `OCG_CreateDuel(duel, options)` + `OCG_DuelOptions` | `Duel::builder(host).seed([u64; 4]).flags(u64).player(who, PlayerConfig).card(NewCard).build()` |
| `OCG_DataReader` callback | `Host::card_data(code) -> Option<CardData>` |
| `OCG_ScriptReader` callback | `Host::load_script(name) -> Option<Cow<[u8]>>` |
| the log callback | `Host::log(kind, message)` |
| `OCG_DuelNewCard(duel, info)` | `DuelBuilder::card(NewCard { .. })`, or `Duel::new_card` after building |
| `OCG_StartDuel(duel)` | `Duel::start()` |
| `OCG_LoadScript(duel, ..)` (global scripts) | `Duel::load_script(name, source)` |

`NewCard` is `OCG_NewCardInfo` (team, duelist, controller, code, location, sequence, position);
`PlayerConfig` is `OCG_Player` (life points, starting draw, draw per turn). The builder rejects an
all-zero seed like `OCG_CreateDuel` does.

```rust
use ocgcore::api::{CardData, Duel, Host, NewCard};
use ocgcore::types::{Location, Player, Position};

struct MyHost;
impl Host for MyHost {
    fn card_data(&mut self, code: u32) -> Option<CardData> { /* database lookup */ todo!() }
    fn load_script(&mut self, name: &str) -> Option<std::borrow::Cow<'_, [u8]>> {
        /* script lookup, e.g. from the corpus */ todo!()
    }
}

let card = NewCard {
    team: Player::One, duelist: 0, controller: Player::One,
    code: 89631139, location: Location::HAND, sequence: 0,
    position: Position::FACEUP_ATTACK,
};
let mut duel = Duel::builder(MyHost)
    .seed([1, 2, 3, 4])
    .flags(0)
    .card(card)
    .build()
    .expect("a non-zero seed");
duel.start();
```

## Running the duel

The byte loop mirrors the C one call for call:

| C++ | Rust (byte API) |
|---|---|
| `OCG_DuelProcess(duel)` | `duel.process() -> Status` (`End` / `Awaiting` / `Continue`), or `try_process()` for the error value |
| `OCG_DuelGetMessage(duel, &len)` | `duel.take_messages() -> Vec<u8>` (framed; `ocgcore::wire::frames` splits it) |
| `OCG_DuelSetResponse(duel, buf, len)` | `duel.respond(&bytes)` |
| (no C++ counterpart: the typed loop) | `duel.next() -> Result<Progress, EngineError>`; answer with `duel.answer(&Response)` |

With the typed API a `Progress::Prompt { events, request }` carries the messages that happened
since the last prompt and a typed `Request`; `Response` variants (`Summon(n)`, `Activate(n)`,
…) answer it. `Progress::Finished { events }` ends the loop.

## Queries

| C++ | Rust |
|---|---|
| `OCG_DuelQueryCount` | `duel.query_count(team, location)` |
| `OCG_DuelQuery` | `duel.query_card(team, location, sequence, flags) -> Option<Vec<u8>>` |
| `OCG_DuelQueryLocation` | `duel.query_location(team, location, flags) -> Vec<u8>` |
| `OCG_DuelQueryField` | `duel.query_field() -> Vec<u8>` |

The fork's extra queries (hand place, player query, player effects) have no C++ counterpart; see
`PORT_STATUS.md` ("Fork extensions").

## Save and restore

`DuelRecord` (`ocgcore::record`) replaces the C++ save data: `duel.record()` gives the record and
`Duel::restore(&record, host)` rebuilds a duel. Inputs (responses, RNG draws, script loads) are
recorded, so a restored duel reproduces the original line for line. The rebuild ends where the
original was when its last input was made: call `duel.next()` (or `process`) to get on to the
prompt it was waiting at, and when that last input was made at a prompt, `pending_request` is set
and `process` must not be called before the answer. `DuelRecord::decode` accepts the serialized
bytes.

## Behaviour differences to know about

- **The gate.** Unported effect shapes make the duel stop loudly (panic or
  `Unsupported`), never silently diverge. `duel.unported_calls()` lists the stubbed script
  functions a running duel met.
- **Starting locations in the C ABI.** `OCG_DuelNewCard` refuses a `loc` that does not fit one
  byte (`LOCATION_FZONE`, `LOCATION_PZONE`, `LOCATION_DECKBOT`): it logs an error and creates no
  card.
- **Pointer-ordered containers.** The C++ core orders some `MSG_CARD_HINT` sequences by pointer;
  the Rust core is deterministic. These rows can differ without either being wrong.
- **Out-of-bounds reads in C++.** A few C++ queries index two-player arrays with `PLAYER_NONE`
  outside `process`; the Rust core answers `false` / a parameter error instead.

[`RUST_PORT.md`](RUST_PORT.md) has the full list of known non-reproducible divergences.