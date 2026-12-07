Skewer: a place to study my own chess games.

## Usage

```
cargo build --release
./target/release/skewer list games-2026-11.pgn
```

`list` takes one or more PGN files and prints each game's date, players,
result, move count and event. Try it on [examples/sample.pgn](examples/sample.pgn).

```
./target/release/skewer show games-2026-11.pgn
```

`show` opens the list of games in the file. Move through it with ↑/↓ (and
PageUp/PageDown, Home/End), press Enter to open a game, and press `q` in the
game to come back to the list. `q` on the list quits; Ctrl-C quits from
anywhere. To open one game straight away, give its number from `skewer list`:
`skewer show games-2026-11.pgn 3`.

Keys while looking at a game:

| Key | |
|---|---|
| → / ← | next / previous move |
| ↑ / ↓ (or Home / End) | start / end of the game |
| f | flip the board |
| Enter (or 1–9 when there are several) | step into the side line at this move |
| q, Esc | out of a side line, back to the game where you left it; in the game, back to the list (or quit, if opened by number) |

Move marks (`16. Bd4?`, `20. Bxg6??`) are shown on the moves, and the codes
some programs write instead (`$1` to `$6`) are shown as the marks they stand
for: `!`, `?`, `!!`, `??`, `!?`, `?!`. Other codes, such as position
assessments, are left out.

Comments in the PGN (`{like this}` after a move) are shown under the board
when you reach that move. Side lines (`(6... Bxc3+ 7. Nxc3 {...})` after a
move) are written out under the board, with their notes and any side lines
inside them, when you're on the move they're an alternative to. Press Enter to play
the side line through on the board, and Esc to come back. Moves with a
comment or a side line are marked `*` in the move list. Clock and engine data that sites store in comments (`[%clk ...]`,
`[%eval ...]`) is left out.

Add `--ascii` to draw pieces as letters (white upper case, black lower case)
if your terminal font shows the chess symbols badly.

## Tests

```
cargo test
```
