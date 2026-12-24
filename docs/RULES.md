# Rules

1v1 Argentine truco, to 30 points, without flor. Player 0 is the *mano*, who leads.

## Tricks

- 40-card Spanish deck, three cards each, best of three tricks.
- Strength, high to low: 1 of swords, 1 of clubs, 7 of swords, 7 of coins, 3s, 2s,
  other 1s, 12s, 11s, 10s, other 7s, 6s, 5s, 4s.
- Trick winner leads next. After a *parda*, the mano leads.
- First trick parda: the next decided trick wins. Any later parda: whoever won the
  first trick wins. Three pardas: the mano wins.

## Envido

- Can be opened only in the first trick, by a player who has not yet played a card.
- If the opponent calls truco first, envido may still be called and is settled first.
  Accepting or raising the truco gives up envido.
- Sequence: envido, envido, real envido, falta envido. Steps can be skipped.
  **Assumption:** plain envido can be repeated once, not more.
- Accepted: 2 per envido, plus 3 for real envido. Falta envido is instead worth what
  the leading player needs to reach 30, at any score (no *malas* rule).
- Refused: the total before the last call, at least 1.
- The mano declares first. The pie declares only a higher score, otherwise says
  *"son buenas"*. Ties go to the mano. Declarations are always truthful.

## Truco

- Truco 2, retruco 3, vale cuatro 4. Refusing costs the stake before the call.
- After an accepted call, only the player who accepted may raise again.
- Players call on their own turn, or in answer to a call.

## Irse al mazo

- Allowed on any own turn. It costs the current stake. The full solver leaves it out, see
  the README.
- **Assumption:** the mano folding before playing a card, with no envido called and no
  truco accepted, costs 2, because the pie loses the chance to call envido. Set
  `Rules::early_mazo` to 1 for tables that charge 1.

## End of the match

Points are awarded in the order they are settled. The hand stops as soon as a player
reaches 30, so envido can end the match before the truco is resolved.
