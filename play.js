import { $, SUITS, NUMBERS, RAISES, numberOf, say, cardButton, cardPicture, isCard, envido, callName, percent, hash, solver } from './common.js';

const failed = () => { $('#game').innerHTML = '<p class="error">The solver could not start in this browser.</p>'; };
// One solver per seat, so that neither learns anything from the other's cards. The third
// only applies the rules, and answers at once because it is never busy.
const [opponent, coach, rules] = [solver(failed), solver(failed), solver(failed)];

const KEY = 'truco-match';
/** The opponent plays its best estimate so far after this long. */
const PATIENCE = 4000;
const wait = ms => new Promise(done => setTimeout(done, ms));
const random = n => {
  // Without the slight bias of a plain remainder.
  const x = new Uint32Array(1), most = 2 ** 32 - (2 ** 32 % n);
  do crypto.getRandomValues(x); while (x[0] >= most);
  return x[0] % n;
};

// ---- The match

function deal() {
  const deck = SUITS.flatMap(s => NUMBERS.map(n => `${n}${s}`));
  for (let i = deck.length - 1; i > 0; i--) {
    const j = random(i + 1);
    [deck[i], deck[j]] = [deck[j], deck[i]];
  }
  const sort = cards => cards.sort((a, b) => numberOf(a) - numberOf(b));
  return { hands: [sort(deck.slice(0, 3)), sort(deck.slice(3, 6))], events: [], said: [], over: null };
}
const newMatch = () => ({ id: Date.now(), score: [0, 0], seat: random(2), number: 1, choices: [], ...deal() });

// Player 0 is the person, 1 the solver. `seat` is the person's: 0 for mano.
let game = newMatch(), past = [], eachMove = true;
let view = null, turn = 0;

const byMano = () => (game.seat === 0 ? game.score : [game.score[1], game.score[0]]);
const book = question => question.split('|').slice(0, 2).join('-');
const questionOf = player =>
  [...byMano(), player === 0 ? game.seat : 1 - game.seat, game.hands[player].join(' '), game.events.join(' ')].join('|');

function save() {
  try {
    localStorage.setItem(KEY, JSON.stringify({ game, past, eachMove }));
  } catch { /* Private windows may not allow it; the match goes on. */ }
}
function restore() {
  try {
    const old = JSON.parse(localStorage.getItem(KEY));
    if (old?.game?.hands) ({ game, past, eachMove } = old);
  } catch { /* Start afresh. */ }
}

const isEnvido = e => ['envido', 'real', 'falta'].includes(e);

/** Goes on until somebody has to decide something. */
async function step() {
  save();
  const now = ++turn;
  const v = await rules.send('look', { question: questionOf(0) });
  if (now !== turn) return;
  if (v.error) return void ($('#game').innerHTML = `<p class="error">${v.error}</p>`);
  view = v;
  if (v.over && !game.over) {
    const match = v.match !== null;
    game.over = { won: (match ? v.match : v.winner) === 1, match, before: game.score, score: v.score };
    save();
  }
  draw();
  if (v.over) return archive(game);
  if (v.declare) return declare(now);
  const question = questionOf(1);
  if (v.mine) {
    review(questionOf(0));
    // Think ahead in the meantime.
    return void opponent.send('ask', { question, name: book(question) });
  }
  thinkAhead(questionOf(0));
  const [answer] = await Promise.all([ask(question), wait(800)]);
  if (now !== turn) return;
  if (answer.error) {
    $('#status').innerHTML = `${answer.error} <button type="button" class="pill">Try again</button>`;
    $('#status button').onclick = step;
    return;
  }
  act(1, choose(answer));
}

/** The solver's move, or its best estimate if that takes long. */
const ask = question => new Promise(done => {
  const start = performance.now();
  let early;
  setTimeout(() => early && done(early), PATIENCE);
  opponent.send('ask', { question, name: book(question) }, null, value => {
    early = value;
    if (performance.now() - start > PATIENCE) done(value);
  }).then(done);
});

function choose({ moves }) {
  if (!moves.length) {
    // The solution does not cover this.
    if (view.answering) return 'no';
    const left = game.hands[1].filter(c => !game.events.includes(c));
    return left[random(left.length)];
  }
  let x = random(2 ** 24) / 2 ** 24 * moves.reduce((sum, m) => sum + m.p, 0);
  const likely = moves.filter(m => m.p > 0);
  const m = likely.find(m => (x -= m.p) < 0) ?? likely.at(-1);
  return m.move === 'card' ? m.cards[random(m.cards.length)] : m.move;
}

function act(player, move) {
  game.said.push(isCard(move) ? { player, card: move } : { player, text: callName(move, view) });
  if (player === 0) {
    const before = game.said.slice(0, -1).map(s => [s.player, s.card ? say(s.card) : s.text]);
    const last = game.events.at(-1);
    game.choices.push({
      hand: game.number, question: questionOf(0), score: game.score, before, move,
      name: isCard(move) ? say(move) : callName(move, view),
      calls: view.calls, view: { stake: view.stake, raised: view.raised },
      answering: view.answering ? (isEnvido(last) ? 'envido' : 'truco') : null,
    });
    judge(game, game.choices.at(-1));
  }
  game.events.push(move);
  step();
}

async function declare(now) {
  const mano = game.seat === 0 ? 0 : 1;
  const worth = game.hands.map(envido);
  const [m, p] = [worth[mano], worth[1 - mano]];
  const said = game.said.length;
  for (const [player, text] of [[mano, `${m}`], [1 - mano, p > m ? `${p} son mejores` : 'Son buenas']]) {
    await wait(800);
    if (now !== turn) return;
    game.said.push({ player, text });
    draw();
  }
  await wait(900);
  if (now !== turn) return;
  game.said.length = said + 2;
  game.events.push(`${m}/${p > m ? p : 'buenas'}`);
  step();
}

function nextHand() {
  $('#next').disabled = true;
  const { match, score } = game.over;
  if (match) game = newMatch();
  else Object.assign(game, { score, seat: 1 - game.seat, number: game.number + 1 }, deal());
  $('#report').innerHTML = '';
  step();
}

// ---- Reviewing

// Questions wait for each other: a newer one would make the solver drop the older one.
const reviews = new Map();
let queue = Promise.resolve(), busy = 0;
function review(question) {
  if (!reviews.has(question)) {
    busy++;
    queue = queue.then(() => coach.send('ask', { question, name: book(question), judge: true }, value => {
      const at = document.querySelector(`[data-progress="${CSS.escape(question)}"]`);
      if (at) at.textContent = `Checking… ${Math.round(value * 100)}%`;
    })).finally(() => busy--);
    reviews.set(question, queue);
  }
  return reviews.get(question);
}
/** Starts on what the person will have to decide, unless there is something to finish. */
function thinkAhead(question) {
  if (!busy) coach.send('ask', { question, name: book(question), judge: true });
}

/** What a point is worth at each score, as a chance to win the match. */
const equity = fetch('data/equity.bin').then(r => r.arrayBuffer()).then(b => new Float32Array(b));
async function pointAt(question) {
  const table = await equity;
  const [m, p] = question.split('|').map(Number);
  const mano = (m, p) => (m >= 30 ? 1 : p >= 30 ? 0 : table[m * 30 + p]);
  // The other player is mano in the next hand.
  return ((1 - mano(p, m + 1)) - (1 - mano(p + 1, m))) / 2;
}

/** Points. Smaller differences are within the solver's error. */
const SMALL = 0.1;
/** Moves the solver makes less often than this show as 0% or less than 1%. */
const NEVER = 0.005;

async function judge(match, choice) {
  const [answer, point] = await Promise.all([review(choice.question), pointAt(choice.question)]);
  reviews.delete(choice.question);
  if (answer.error) choice.failed = true;
  else {
    // When a point hardly matters any more, neither do mistakes.
    const scale = Math.max(point, 0.01);
    choice.moves = answer.moves.map(({ move, cards, p, cost }) => ({ move, cards, p, loss: cost / scale }));
    const mine = choice.moves.find(m => fits(m, choice.move));
    // What the solver does itself is no mistake; what is left there is its own error.
    choice.loss = !mine || mine.p >= 0.1 || mine.loss < SMALL ? 0 : mine.loss;
  }
  save();
  if (match === game) drawCoach();
  archive(match);
}
const fits = (m, move) => (isCard(move) ? m.cards.includes(move) : m.move === move);

/** The situations to look for habits in. `did` tells whether a move counts. */
const HABITS = {
  foldTruco: {
    name: 'Truco: not accepting', when: c => c.answering === 'truco', did: m => m === 'no',
    more: 'You fold to truco too often', less: 'You fold to truco too rarely',
  },
  foldEnvido: {
    name: 'Envido: not accepting', when: c => c.answering === 'envido', did: m => m === 'no',
    more: 'You turn down envido too often', less: 'You accept envido too often',
  },
  callEnvido: {
    name: 'Envido: calling it', when: c => !c.answering && c.calls.some(isEnvido), did: isEnvido,
    more: 'You call envido too often', less: 'You call envido too rarely',
  },
  callTruco: {
    name: 'Truco: calling or raising', when: c => !c.answering && c.calls.includes('truco'), did: m => m === 'truco',
    more: 'You call truco too often', less: 'You call truco too rarely',
  },
  cards: { name: 'Choosing a card', when: c => isCard(c.move), did: () => false },
};

/** Which habit a mistake belongs to. */
function blame(c) {
  if (c.answering) return c.answering === 'truco' ? 'foldTruco' : 'foldEnvido';
  const best = c.moves.reduce((a, b) => (b.p > a.p ? b : a)).move;
  const wrong = isCard(c.move) ? best : c.move;
  return isEnvido(wrong) ? 'callEnvido' : wrong === 'truco' ? 'callTruco' : 'cards';
}

function count(choices) {
  const out = Object.fromEntries(Object.keys(HABITS).map(k => [k, { n: 0, did: 0, expected: 0, spread: 0, loss: 0 }]));
  for (const c of choices) {
    if (!c.moves?.length) continue;
    for (const [k, h] of Object.entries(HABITS)) {
      if (!h.when(c)) continue;
      const p = Math.min(1, c.moves.filter(m => h.did(m.move)).reduce((sum, m) => sum + m.p, 0));
      out[k].n++;
      out[k].did += h.did(c.move) ? 1 : 0;
      out[k].expected += p;
      out[k].spread += p * (1 - p);
    }
    out[blame(c)].loss += c.loss;
  }
  return out;
}
const sum = counts => Object.fromEntries(Object.keys(HABITS).map(k => [k, counts.reduce((a, c) => {
  Object.keys(a).forEach(x => { a[x] += c[k][x]; });
  return a;
}, { n: 0, did: 0, expected: 0, spread: 0, loss: 0 })]));

/** Differences that luck does not easily explain, costliest first. */
const habits = counts => Object.entries(counts).filter(([k, c]) => {
  const off = Math.abs(c.did - c.expected);
  return HABITS[k].more && c.n >= 4 && off >= 1 && off > 1.5 * Math.sqrt(c.spread + 0.1);
}).sort((a, b) => b[1].loss - a[1].loss).map(([k, c]) => {
  const usual = c.expected < 0.5 ? 'hardly ever would' : `would have about ${Math.round(c.expected)} times`;
  return `<strong>${c.did > c.expected ? HABITS[k].more : HABITS[k].less}</strong>: ${c.did} of ${c.n} times. The solver ${usual}.`;
});

/** Adds a finished match to the totals once everything in it has been reviewed. */
function archive(match) {
  if (!match.over?.match) return;
  if (!match.archived && match.choices.every(c => c.moves || c.failed)) {
    match.archived = true;
    past.push({ id: match.id, score: match.over.score, won: match.over.won, hands: match.number, counts: count(match.choices) });
    save();
  }
  if (match === game) drawReport();
}

// ---- Drawing

const lostIn = choices => choices.reduce((sum, c) => sum + (c.loss ?? 0), 0);

function drawScore() {
  if (!view) return;
  const { score } = view;
  // Without a review after each move, the total must not give away how the hand is going.
  const lost = lostIn(game.choices.filter(c => eachMove || game.over || c.hand !== game.number));
  $('#score').innerHTML = `<span class="side">You</span><b>${score[0]}</b><i>–</i><b>${score[1]}</b><span class="side">Solver</span>
    <p>Hand ${game.number}, first to 30</p>
    <p>You gave up <strong class="${lost ? 'lost' : ''}">${points(lost)}</strong> so far</p>`;
}

function draw() {
  const { hands, said, over, seat } = game;
  const focused = $('#game').contains(document.activeElement);
  const name = player => `<div class="who">${player ? 'Solver' : 'You'}${(player === 0) === (seat === 0) ? '<small>mano</small>' : ''}</div>`;

  const played = [0, 1].map(player => said.filter(s => s.player === player && s.card).map(s => s.card));
  const bubble = player => {
    const last = said.filter(s => s.player === player).at(-1);
    return last?.text ? `<span class="bubble">${last.text}</span>` : '';
  };
  const latest = said.at(-1)?.card;
  const tricks = [0, 1, 2].map(i => `<div class="trick">${[1, 0].map(player => {
    const c = played[player][i];
    const won = view.tricks[i] === (player === 0 ? 1 : 0);
    return c ? cardPicture(c, `${player ? '' : 'mine'} ${won ? 'won' : ''} ${c === latest ? 'new' : ''}`) : '';
  }).join('')}<span class="result">${{ 1: 'You win', 0: 'Solver wins', tie: 'Parda' }[view.tricks[i]] ?? ''}</span></div>`).join('');
  const theirs = hands[1].map((c, i) => over
    ? cardPicture(c, played[1].includes(c) ? 'gone' : '')
    : `<span class="card back ${i < 3 - played[1].length ? '' : 'away'}"></span>`).join('');
  const canPlay = view.mine && !view.answering;
  const mine = hands[0].map(c => cardButton(c, !canPlay || played[0].includes(c), played[0].includes(c) ? 'away' : '')).join('');

  $('#game').innerHTML = `
    <div class="seat">${name(1)}<div class="row small">${theirs}</div>${bubble(1)}</div>
    <div class="tricks">${tricks}</div>
    <p class="stake">${view.stake > 1 ? `${RAISES[view.stake - 1]}: ${view.stake} points` : ''}</p>
    <div class="seat">${name(0)}<div class="row">${mine}</div>${bubble(0)}</div>
    <p id="status" role="status">${status()}</p>
    <div class="calls">${view.mine && !over ? view.calls.map(c =>
    `<button type="button" data-call="${c}">${callName(c, view)}</button>`).join('') : ''}
    ${over ? `<button type="button" class="main" id="next">${over.match ? 'New match' : 'Next hand'}</button>` : ''}</div>`;
  $('#game').querySelectorAll('[data-card], [data-call]').forEach(b => {
    b.onclick = () => {
      // A second click must not count for the next decision.
      $('#game').querySelectorAll('button').forEach(b => { b.disabled = true; });
      act(0, b.dataset.card ?? b.dataset.call);
    };
  });
  if (over) $('#next').onclick = nextHand;
  if (focused) $('#game button:not(:disabled)')?.focus({ preventScroll: true });
  drawCoach();
}

function status() {
  const { over, said } = game;
  if (over) {
    const [me, them] = [0, 1].map(i => over.score[i] - over.before[i]);
    const gained = [me && `you get ${me}`, them && `the solver gets ${them}`].filter(Boolean).join(', ');
    const what = over.match ? 'match' : 'hand';
    return `<strong>${over.won ? `You win the ${what}` : `The solver wins the ${what}`}</strong>${gained ? `: ${gained}` : ''}.`;
  }
  if (view.declare) return 'Envido!';
  if (!view.mine) return 'The solver is thinking…';
  if (!view.answering) return said.length ? 'Your turn.' : 'You are mano, so you start. Play a card or make a call.';
  return `The solver says <strong>${game.said.filter(s => s.player === 1 && s.text).at(-1).text.toLowerCase()}</strong>. Your answer?`;
}

const points = x => `${x.toFixed(1)} ${x.toFixed(1) === '1.0' ? 'point' : 'points'}`;
const moveName = (m, c) => (m.move === 'card'
  ? `${cardPicture(m.cards[0])} ${m.cards.length > 1 ? `${numberOf(m.cards[0])} (any)` : say(m.cards[0]).replace('de ', '')}`
  : callName(m.move, c.view));

function verdict(c) {
  if (c.failed) return '<span class="grade">Not checked</span>';
  if (!c.moves) return `<span class="grade" data-progress="${c.question}">Checking…</span>`;
  if (!c.moves.some(m => fits(m, c.move))) return '<span class="grade">Not in the solution</span>';
  return c.loss ? `<span class="grade lost">−${points(c.loss)}</span>` : '';
}
const solution = (c, all = true) => `<div class="moves">
  <div class="move heads"><span>Move</span><span>Solver plays it</span><span class="cost">Points lost</span></div>${c.moves.filter(m => all || m.p >= NEVER || fits(m, c.move)).sort((a, b) => b.p - a.p || a.loss - b.loss).map(m => `
  <div class="move ${m.p < NEVER ? 'never' : ''} ${fits(m, c.move) ? 'yours' : ''}">
    <span class="name">${moveName(m, c)}</span><span class="bar"><i style="width:${m.p * 100}%"></i></span>
    <span class="pct">${percent(m.p)}</span><span class="cost">${m.p >= 0.1 ? '' : m.loss >= SMALL ? `−${m.loss.toFixed(1)}` : m.p < NEVER ? '&lt;0.1' : ''}</span></div>`).join('')}</div>`;

function drawCoach() {
  drawScore();
  const list = game.choices.filter(c => c.hand === game.number);
  const ready = eachMove || game.over;
  $('#coach').innerHTML = `<h2>Review of your moves</h2>
    <fieldset aria-label="When to show the review">${[[true, 'After each move'], [false, 'After each hand']].map(([v, text]) =>
    `<label><input type="radio" name="when" ${v === eachMove ? 'checked' : ''}><span>${text}</span></label>`).join('')}</fieldset>
    ${!list.length ? '<p class="note">After you move, this shows how often the solver would make each move, and what yours cost.</p>'
    : !ready ? `<p class="note">${list.length} ${list.length === 1 ? 'choice' : 'choices'} so far. The review comes when the hand ends.</p>`
    : list.map((c, i) => `<details class="choice" ${i === list.length - 1 || c.loss ? 'open' : ''}>
      <summary>${c.name} ${verdict(c)}</summary>${c.moves?.length ? solution(c) : ''}</details>`).reverse().join('')}`;
  $('#coach').querySelectorAll('[name=when]').forEach((b, i) => {
    b.onchange = () => { eachMove = i === 0; save(); drawCoach(); };
  });
}

const table = counts => `<div class="wide"><table>
  <tr><th>Situation</th><th>You</th><th>Solver</th><th>Points lost</th></tr>
  ${Object.entries(counts).filter(([, c]) => c.n || c.loss).map(([k, c]) => `<tr><td>${HABITS[k].name}</td>
    <td>${HABITS[k].more ? `${c.did} of ${c.n}` : `${c.n} times`}</td><td>${HABITS[k].more ? c.expected.toFixed(1) : ''}</td><td>${c.loss.toFixed(1)}</td></tr>`).join('')}
  </table></div>`;
const list = items => `<ul>${items.map(x => `<li>${x}</li>`).join('')}</ul>`;

function drawReport() {
  const { over, choices, number } = game;
  const waiting = choices.filter(c => !c.moves && !c.failed).length;
  const counts = count(choices);
  const lost = lostIn(choices);
  const worst = choices.filter(c => c.loss).sort((a, b) => b.loss - a.loss).slice(0, 5);
  const found = habits(counts);
  const all = sum(past.map(m => m.counts));
  $('#report').innerHTML = `<h2>${over.won ? 'You won' : 'The solver won'} ${Math.max(...over.score)}–${Math.min(...over.score)}</h2>
    <p>Your choices gave up <strong>${points(lost)}</strong> in ${number} ${number === 1 ? 'hand' : 'hands'}, compared with perfect play. The rest was luck.</p>
    ${waiting ? `<p class="note">Still checking ${waiting} of your choices…</p>` : ''}
    <h3>Patterns</h3>
    ${found.length ? list(found) : '<p>Nothing that stands out in a single match.</p>'}
    ${table(counts)}
    <h3>Biggest mistakes</h3>
    ${worst.length ? `<ol class="worst">${worst.map(c => `<li>
      <p>Hand ${c.hand}, at ${c.score.join('–')}: <strong>${c.name}</strong> ${verdict(c)}</p>
      ${c.before?.length ? `<p class="note">${c.before.map(([player, text]) => `${player ? 'Solver' : 'You'}: ${text}`).join(' · ')}</p>` : ''}
      <div class="row">${c.question.split('|')[3].split(' ').map(x => cardPicture(x)).join('')}</div>
      ${solution(c, false)}<a href="./${hash(c.question)}.review" target="_blank">Open in the solver</a></li>`).join('')}</ol>` : '<p>None. Well played!</p>'}
    ${past.length > 1 ? `<h3>All your matches</h3>
      <p>${past.filter(m => m.won).length} won of ${past.length}. You gave up ${points(Object.values(all).reduce((a, c) => a + c.loss, 0) / past.reduce((a, m) => a + m.hands, 0) * 10)} per ten hands.</p>
      ${list(habits(all))}${table(all)}` : ''}`;
}

const restart = $('#restart');
restart.onclick = () => {
  // Ask first, in the button itself.
  if (!restart.classList.contains('sure') && !game.over?.match && game.events.length) {
    restart.classList.add('sure');
    restart.textContent = 'Give up this match?';
    setTimeout(() => { restart.classList.remove('sure'); restart.textContent = 'Start a new match'; }, 4000);
    return;
  }
  restart.classList.remove('sure');
  restart.textContent = 'Start a new match';
  game = newMatch();
  $('#report').innerHTML = '';
  step();
};

restore();
// Whatever was still being reviewed when the page was closed.
game.choices.filter(c => !c.moves).forEach(c => { delete c.failed; judge(game, c); });
step();
