# truco-solver

A game-theory optimal (GTO) solver for 1v1 Argentine truco: to 30 points, no flor.
**[Use it in your browser](https://ivoelbert.github.io/truco-solver/).**

Give it the match score, your cards and what has happened, and it says how often to make
each move and what the other moves would cost you.

You can also **[play a match against it](https://ivoelbert.github.io/truco-solver/play.html)**.
It reviews each of your choices, and after the match it shows your biggest mistakes and habits
such as folding to truco too often.

The exact rules, including two that vary between tables, are in
[docs/RULES.md](docs/RULES.md).

## What the answers mean

```
$ truco-solver ask data 24-24 mano "3e 1b 5c"
 12.5%  costs  0.04%  play 5c
  9.4%  costs  0.01%  play 3e
  0.0%  costs  1.69%  play 1b
  0.0%  costs  0.25%  truco
 76.6%  costs  0.01%  envido
  1.6%  costs  0.00%  real envido
  0.0%  costs  4.00%  falta envido
```

The first number is how often to make the move. The second is the chance of winning the
**match** that it gives up against the best move. Cards are written as number and suit:
**e**spada, **b**asto, **o**ro, **c**opa.

The strategy is (close to) a Nash equilibrium: no opponent can beat it on average, apart
from luck and the advantage of being mano. It does not try to exploit weak players.

## Running it

Needs a stable [Rust](https://rustup.rs) toolchain.

```sh
cargo run --release -- sweep data          # solve every score; takes days, can be resumed
cargo run --release -- ask data 12-20 pie "7e 6e 1b" 3c envido no truco
scripts/build-web.sh data                  # the web page, into dist/
cargo test
```

Scores are always `mano-pie`. Events go in the order they happened, for both players:
cards, `envido`, `real`, `falta`, `truco` (also for retruco and vale cuatro), `quiero`,
`no`. After an accepted envido, add the declared scores with the mano's first, such as
`27/buenas` or `27/30`.

Solving takes up to 7 GB of memory. The published solution took about 5 to 8 minutes for each
of the 900 scores on two cores, and up to 45 minutes for the weakest ones. Several machines can
share the work with `sweep --only`.

The page needs the `wasm32-unknown-unknown` target (`rustup target add`) and any static
file server. It runs entirely in the browser.

## How it works

Truco has about 8 × 10¹² decision points per hand at each match score, too many to list.
Three things bring that down without giving up on real hands or real bets:

1. **Equivalent hands.** Only the strengths of your cards and your envido matter, so the
   9,880 possible hands fall into 1,476 classes. All of them are solved at once.
2. **Decisions until the envido is settled are solved in advance** for each match score,
   with the rest of the hand included in the solution.
3. **The rest is solved on the spot**, from the hands that each player can still have given
   everything they did: first the rest of the first trick, then tricks two and three with
   the real cards, suits included. A first estimate takes a few seconds,
   and the full answer up to half a minute in a slow browser.

Solving on the spot has a catch: the opponent may have played in an odd way to get there,
with hands that nobody expects. So the stored solution also notes what every hand was worth
when the envido was settled, and the solver looks for a strategy that gives none of them
more than that ("safe" solving).

The review of a match does without that. Safe solving gives a sound strategy, but for a hand
that a perfect player would not have at that point, such as an envido called with 5, it can
advise one move and report another as better. So your opponent plays the safe strategy, while
your choices are judged by a solution for the hands that both players are likely to have.

Tricks two and three have hundreds of thousands of public situations at each score. All of
them take part, but there is only memory for the likeliest few thousand to learn on their
own, counting those that one player alone could bring about. The others share what they learn
with similar ones.

The algorithm is predictive CFR+, over every hand of both players at each step, with no
sampling. Players maximise the chance of winning the match, not points: scores are solved
backwards from 29-29, and each one uses the results of the later ones.

| File | What it does |
|---|---|
| `src/cards.rs`, `src/envido.rs` | Cards, envido scores and bets |
| `src/public.rs` | What both players can see, and the legal moves |
| `src/classes.rs` | Groups of equivalent hands |
| `src/endgame.rs` | Tricks two and three by strength, for solving whole hands |
| `src/endgame/real.rs` | Tricks two and three with real cards, for answering questions |
| `src/first_trick.rs` | Solver for the whole hand at one score |
| `src/gate.rs` | Safe solving in the middle of a hand |
| `src/rows.rs` | Fast arithmetic on rows of hands |
| `src/sweep.rs` | Solves all the scores |
| `src/advisor.rs` | Answers a question about a hand in progress |
| `src/response.rs` | Independent check: a perfect opponent on the real deck |
| `src/wasm.rs`, `web/` | The web page |
| `src/engine.rs`, `src/cfr.rs`, `src/games.rs` | Small, exact versions of the game (`mini`, `envido`) |

## How good it is

The yardstick is how much the best possible counter-strategy would gain, with the solver's
strategy fixed and known. At a true equilibrium that is zero.

| | Points per hand |
|---|---|
| Until the envido is settled, typical score | 0.005 |
| Until the envido is settled, worst score | 0.020 |
| Tricks two and three on the real deck | 0.004 to 0.005 |
| Whole hand | 0.004 to 0.012 |

The first two come from the solver's own model of the game, over the 719 scores where a point
matters. The third is an independent check with real cards at 24-24 and 12-15
(`examples/live.rs`), and assumes the first trick was played normally.

The whole-hand figures let the opponent deviate anywhere (`examples/whole.rs`). They were
measured at 24-24, 12-15, 27-26 and 14-28, on solutions made for the purpose with about the
same work as the published ones. There was only time to solve the most frequent situations
after the envido again, and the rest count with their stored solution, so take them as an
indication.

Differences between moves under 0.3% of match-winning chance are within the error, and more
than that after moves that are rarely right.

## Simplifications

- Until the first trick ends, declared envido scores are remembered in groups (20 to 25,
  26 to 28 and so on) and suits affect the odds on average. The advisor itself uses the
  exact declared scores and cards to work out what the opponent may have.
- Going *al mazo* is left out. Under these rules it never beats playing on, since you can
  refuse the next call and lose no more than by folding now.
- Moves that cannot help, such as raising a truco when the current stake already wins you
  the match, are allowed but not analysed.
