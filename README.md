Skewer: a place to study my own chess games.

## Usage

```
cargo build --release
./target/release/skewer list games-2026-11.pgn
```

`list` takes one or more PGN files and prints each game's date, players,
result, move count and event. Try it on [examples/sample.pgn](examples/sample.pgn).

```
./target/release/skewer show games-2026-11.pgn 3
```

`show` opens game 3 from that list on a board. Keys:

| Key | |
|---|---|
| → / ← | next / previous move |
| ↑ / ↓ (or Home / End) | start / end of the game |
| f | flip the board |
| q, Esc | quit |

Comments in the PGN (`{like this}` after a move) are shown under the board
when you reach that move, and moves with a comment are marked `*` in the move
list. Clock and engine data that sites store in comments (`[%clk ...]`,
`[%eval ...]`) is left out.

Add `--ascii` to draw pieces as letters (white upper case, black lower case)
if your terminal font shows the chess symbols badly.

## Tests

```
cargo test
```
