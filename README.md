Skewer: a place to study my own chess games.

## Usage

```
cargo build --release
./target/release/skewer list games-2026-11.pgn
```

`list` takes one or more PGN files and prints each game's date, players,
result, move count and event. Try it on [examples/sample.pgn](examples/sample.pgn).

PGN files can be saved as UTF-8 or, as some programs still do, in the older
Latin-1 / Windows-1252 encoding; skewer reads both, so names like
`Müller, Jürgen` come out right either way.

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

## Finding games

```
./target/release/skewer find games/ --opponent hargreaves
./target/release/skewer find games/ --opponent caro_can --result loss --colour black
./target/release/skewer find games/ --opening dragon --colour black
./target/release/skewer find games/ --position "1. e4 c5 2. c3 Nf6 3. e5 Nd5 4. d4 cxd4 5. Nf3 Nc6 6. cxd4 d6"
./target/release/skewer find games/ --result loss --in November
./target/release/skewer find games/ --since "1 September"
```

`find` searches every `.pgn` file in a folder at once (you can also give
files, or several folders) and lists the games that fit, oldest first, in the
same list `skewer show` uses: move through it with ↑/↓, press Enter to step
through a game, `q` to come back to the list, and `q` again to quit. Add
`--ascii` to draw pieces as letters.

With `--print`, or when the output goes to a file or another program, the
list is printed instead, with the file each game is in and its number there
(`skewer show games/league.pgn 3` opens it), and with the games that were
left out named under it. Give any of:

| Option | |
|---|---|
| `--opponent NAME` | games against that player |
| `--opening NAME` | games in an opening with every word of NAME in its name |
| `--position MOVES` | games that reach the position after MOVES, by any move order |
| `--in DATE` | games played in that year, month or day |
| `--since DATE`, `--until DATE` | games played on or after / on or before DATE |
| `--result win\|loss\|draw` | how the game went for you |
| `--colour white\|black` | the colour you played (`--color` works too) |

The opponent's name is matched on whole words, ignoring case and order:
`hargreaves` and `paul hargreaves` both find `Hargreaves, Paul`, but `knight`
doesn't find `knightowl99`. If the name fits more than one player, they're
named under the list with their number of games. Games played on the same
day are put in order by their start time when the file has one (`UTCTime` or
`StartTime`), and games without a date come last.

### Openings

A game's opening is taken from its `Opening` tag when the file has one (lichess
writes them), and otherwise worked out from the moves, so league games typed
up without tags are found too. skewer has a list of over 500 named
openings, using the names lichess uses, in
[src/openings.tsv](src/openings.tsv). It plays the game through and names it
after the last position from the list that it reaches. Positions are compared,
not move orders, so a Dragon reached by `2. Nc3` and `3. Nf3` is still a
Dragon.

`--opening` matches whole words, ignoring case, accents and apostrophes, and
takes "defence" as "defense" and a plural as the singular: `dragon`,
`Dragons`, `kings indian` and `grunfeld` all work. `dragon` also finds the
Accelerated Dragon, since that's in its name. When searching by opening, the
list gets an Opening column, and the openings found are counted under it.

### Positions

`--position` takes the moves to a position, written as in a PGN (move numbers
are optional), and finds the games that reach that exact position at any
point: the same pieces on the same squares, the same side to move and the
same castling rights. Games that got there by another move order count, and
games that went on past it count too. The list gets a "Reached at" column with
the move after which each game got there. If one of the moves can't be
played, skewer says which.

### Dates

Dates can be written `2026-09-01` (or with `.` or `/`), `2026-09`, `2026`,
`"1 September"`, `"Sep 1 2026"`, `November` or `"November 2026"`. Without a
year, skewer takes the most recent one that has already begun, so in December
2026 `November` means November 2026 and `"25 December"` means last Christmas.
`--since` and `--until` include the day, month or year given: `--until
November` runs to the end of November. Use `--in`, or `--since` and `--until`,
not both.

A game is dated by its `Date` tag (or `UTCDate`). A game with no date, or one
like `2026.??.??` that doesn't say enough to tell whether it's in the range,
is left out and named under the list, so you can see what was missed.

### Telling skewer who you are

`--result` and `--colour` need to know which player is you. Tell skewer the
names you play under once per folder:

```
./target/release/skewer me games/ "Reed, Milo" miloreed77
```

They're kept in `skewer-me.txt` in the folder, so they go wherever the folder
goes; it's a plain list, one name per line, that you can also edit by hand.
`skewer me games/` on its own shows the names, how many games each one is
in, and how many games have none of them. Running it with more names adds
them; `--forget NAME` takes one off. Names match the same way as
`--opponent`, so `Reed, Milo` also covers `Milo Reed`.

Once your names are known, `--opponent` only looks at the other player. If
skewer can't tell which player is you in a game (neither name is yours, or
both are), `--result` and `--colour` leave it out and say so under the list,
naming the games so you can add a missing name.

## Tests

```
cargo test
```
