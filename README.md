# truco-solver

Working towards a game-theory optimal (GTO) solver for 1v1 Argentine truco: to 30
points, no flor. The exact rules are in [docs/RULES.md](docs/RULES.md).

**Status:** the rules engine is complete, and simplified games are solved. The full
40-card game is not solved yet.

## Try it

Needs a stable [Rust](https://rustup.rs) toolchain.

```sh
cargo test
cargo run --release -- envido --score 20-20   # envido on its own, full deck
cargo run --release -- mini                   # full rules, seven-card deck, at 29-29
cargo run --release -- mini --no-envido --score 0-0
cargo run --release -- size                   # how big is the full game?
```

## How it works

Truco is a two-player zero-sum game with hidden cards, so it has a Nash equilibrium: a
strategy that no opponent can beat on average, apart from the advantage of position.
The solver approximates it with CFR+, then measures **exploitability**, the average
number of points per hand a perfect opponent would gain. Zero is a perfect solution.

| File | What it does |
|---|---|
| `src/cards.rs` | Deck, card strength, envido scores |
| `src/envido.rs` | Envido betting sequence and point values |
| `src/engine.rs` | Rules for a complete hand |
| `src/cfr.rs` | CFR+, exact best response, exploitability |
| `src/games.rs` | Envido-only and small-deck games for the solver |

## What the simplified games leave out

- `envido` ignores the tricks. In real truco, calling and declaring reveal your cards,
  so its output is **not** advice for a real hand.
- `mini` uses a tiny deck, so both players can guess a lot about each other's cards.
- Payoffs are points, not the chance of winning the match. The two only agree at 29-29.

## Roadmap

- [x] Rules engine
- [x] Envido-only and small-deck solvers, with exploitability
- [ ] Full deck at a fixed score. A plain tree has about 8 × 10¹² decision points, so
      this needs sampling and grouping of equivalent hands
- [ ] All 900 scores, backwards from 29-29, maximising the chance of winning the match
- [ ] Interface to look up spots, play against the solver and review mistakes
