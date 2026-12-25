const $ = s => document.querySelector(s);
const SUITS = ['e', 'b', 'o', 'c'];
const SUIT = { e: 'de espada', b: 'de basto', o: 'de oro', c: 'de copa' };
const NUMBERS = [1, 2, 3, 4, 5, 6, 7, 10, 11, 12];
const STRENGTHS = ['4', '5', '6', '7 copa/basto', '10', '11', '12', '1 copa/oro', '2', '3', '7 de oro', '7 de espada', '1 de basto', '1 de espada'];
const RAISES = ['', 'Truco', 'Retruco', 'Vale cuatro'];

const state = { score: [0, 0], seat: 0, hand: [], events: [] };
let view = null, turn = 0;

// ---- Talking to the solver

const worker = new Worker('worker.js');
const waiting = new Map();
let last = 0;
worker.onmessage = ({ data: { id, type, value } }) => {
  const w = waiting.get(id);
  if (type === 'progress') return w?.progress?.(value);
  if (type === 'early') return w?.early?.(value);
  waiting.delete(id);
  w?.done(value);
};
worker.onerror = () => { $('#panel').innerHTML = '<p class="error">The solver could not start in this browser.</p>'; };
const send = (kind, extra, progress, early) => new Promise(done => {
  const id = ++last;
  waiting.set(id, { done, progress, early });
  worker.postMessage({ id, kind, ...extra });
});

const seats = () => (state.seat === 0 ? state.score : [state.score[1], state.score[0]]);
const question = () => [...seats(), state.seat, state.hand.join(' '), state.events.join(' ')].join('|');
// ---- Cards

const numberOf = c => +c.slice(0, -1);
const suitOf = c => c.slice(-1);
const say = c => `${numberOf(c)} ${SUIT[suitOf(c)]}`;
const face = c => `<b>${numberOf(c)}</b><svg aria-hidden="true"><use href="#suit-${suitOf(c)}"/></svg>`;
const cardButton = (c, off, extra = '') =>
  `<button type="button" class="card ${suitOf(c)} ${extra}" data-card="${c}" aria-label="${say(c)}" ${off ? 'disabled' : ''}>${face(c)}</button>`;
const cardPicture = (c, extra = '') => `<span class="card ${suitOf(c)} ${extra}" role="img" aria-label="${say(c)}">${face(c)}</span>`;
const deck = gone => `<div class="deck">${SUITS.flatMap(s => NUMBERS.map(n => `${n}${s}`))
  .map(c => cardButton(c, gone.includes(c), gone.includes(c) ? 'gone' : '')).join('')}</div>`;
const isCard = e => /^\d+[eboc]$/.test(e);
function envido(cards) {
  const worth = c => (numberOf(c) >= 10 ? 0 : numberOf(c));
  let best = Math.max(...cards.map(worth));
  cards.forEach((a, i) => cards.slice(i + 1).forEach(b => {
    if (suitOf(a) === suitOf(b)) best = Math.max(best, 20 + worth(a) + worth(b));
  }));
  return best;
}

// ---- Drawing

const callName = c => ({
  envido: 'Envido', real: 'Real envido', falta: 'Falta envido', quiero: 'Quiero', no: 'No quiero',
  truco: RAISES[view.stake + (view.raised ? 1 : 0)],
})[c];
const table = () => state.hand.length < 3 ? '' : `
  <div class="table">
    <span class="who">Opponent</span><div class="row">${row(1)}</div>
    <span class="who">You</span><div class="row">${row(0)}</div>
  </div>
  <ul class="log">${history.map(h => `<li><i>${h.mine ? 'You:' : 'Opponent:'}</i> ${h.text}</li>`).join('')}</ul>`;

/** What happened, with who did it: `{mine, card}` or `{mine, text}`. */
let history = [];

function row(side) {
  const played = history.filter(h => h.card && h.mine === (side === 0)).map(h => h.card);
  const out = played.map((c, i) => cardPicture(c, view?.tricks[i] === (side === 0 ? 1 : 0) ? 'won' : ''));
  if (side === 0) {
    const left = state.hand.filter(c => !played.includes(c));
    if (left.length) out.push('<span style="width:14px"></span>', ...left.map(c => cardPicture(c)));
  } else {
    while (out.length < 3) out.push('<span class="card empty"></span>');
  }
  return out.join('');
}

async function draw() {
  const now = ++turn;
  send('stop');
  save();
  $('#mine').value = state.score[0];
  $('#theirs').value = state.score[1];
  document.querySelector(`input[name=seat][value="${state.seat}"]`).checked = true;
  $('#undo').disabled = !state.events.length && !state.hand.length;
  $('#fresh').disabled = !state.hand.length;
  const panel = $('#panel');
  if (state.hand.length < 3) {
    history = [];
    $('#table').innerHTML = '';
    panel.innerHTML = `<h2>Which cards do you have?</h2><p class="hint">${3 - state.hand.length} more to pick</p>${deck([])}`;
    panel.querySelectorAll('[data-card]').forEach(b => {
      const on = state.hand.includes(b.dataset.card);
      b.setAttribute('aria-pressed', on);
      if (on) b.style.outline = '3px solid var(--gold)';
      b.onclick = () => {
        state.hand = on ? state.hand.filter(c => c !== b.dataset.card) : [...state.hand, b.dataset.card];
        draw();
      };
    });
    return;
  }
  // Replay, to know who did what.
  const all = [];
  let seen;
  for (let n = 0; n <= state.events.length; n++) {
    const part = { ...state, events: state.events.slice(0, n) };
    const q = [...seats(), part.seat, part.hand.join(' '), part.events.join(' ')].join('|');
    const v = await send('look', { question: q });
    if (now !== turn) return;
    if (v.error) { seen = v; break; }
    view = v;
    const e = state.events[n];
    if (e === undefined) { seen = v; break; }
    if (v.declare) {
      const [m, p] = e.split('/');
      const mano = state.seat === 0;
      all.push({ mine: mano, text: `${m}` }, { mine: !mano, text: p === 'buenas' ? 'Son buenas' : `${p} son mejores` });
    } else if (isCard(e)) all.push({ mine: v.mine, card: e, text: say(e) });
    else all.push({ mine: v.mine, text: callName(e) });
  }
  history = all;
  $('#table').innerHTML = table();
  if (seen.error) return void (panel.innerHTML = `<p class="error">${seen.error}</p>`);
  if (seen.over) return drawOver(panel);
  if (seen.declare) return drawDeclare(panel);
  if (!seen.mine) {
    drawTheirs(panel);
    // Think ahead in the meantime.
    return void send('ask', { question: question(), name: seats().join('-') });
  }
  await drawAdvice(panel, now);
}

const act = (...events) => { state.events.push(...events); draw(); };

function drawTheirs(panel) {
  const answer = view.answering;
  const gone = [...state.hand, ...state.events.filter(isCard)];
  panel.innerHTML = `<h2>What does your opponent do?</h2>
    <div class="calls">${view.calls.map(c => `<button type="button" data-call="${c}">${callName(c)}</button>`).join('')}</div>
    ${answer ? '' : `<p class="note">Or pick the card they play:</p>${deck(gone)}`}`;
  wire(panel);
}

function wire(panel) {
  panel.querySelectorAll('[data-call]').forEach(b => { b.onclick = () => act(b.dataset.call); });
  panel.querySelectorAll('[data-card]').forEach(b => { b.onclick = () => act(b.dataset.card); });
}

function drawDeclare(panel) {
  const mine = envido(state.hand);
  if (state.seat === 0) {
    panel.innerHTML = `<h2>You say ${mine}. What does your opponent say?</h2>
      <form class="calls"><button type="button" class="main" id="good">Son buenas</button>
      ${mine < 33 ? `<input id="said" type="number" min="${mine + 1}" max="33" inputmode="numeric" placeholder="More" aria-label="Their envido"><button>They have more</button>` : ''}</form><p class="error"></p>`;
    $('#good').onclick = () => act(`${mine}/buenas`);
  } else {
    panel.innerHTML = `<h2>What envido does your opponent say?</h2>
      <form class="calls"><input id="said" type="number" min="0" max="33" inputmode="numeric" aria-label="Their envido"><button class="main">Continue</button></form>
      <p class="note">You have ${mine}. Ties go to the mano.</p><p class="error"></p>`;
  }
  $('#panel form').noValidate = true;
  $('#panel form').onsubmit = e => {
    e.preventDefault();
    const n = $('#said').valueAsNumber;
    const real = (n >= 0 && n <= 7) || (n >= 20 && n <= 33);
    if (!Number.isInteger(n) || !real) return void ($('#panel .error').textContent = 'Envido goes from 0 to 7, or from 20 to 33.');
    if (state.seat === 0 && n <= mine) return void ($('#panel .error').textContent = `That does not beat your ${mine}, so they would say “son buenas”.`);
    act(state.seat === 0 ? `${mine}/${n}` : `${n}/${mine > n ? mine : 'buenas'}`);
  };
  if (state.seat === 1) $('#said').focus();
}

function drawOver(panel) {
  const match = view.match !== null;
  const won = match ? view.match : view.winner;
  panel.innerHTML = `<h2>${won ? 'You win' : 'Your opponent wins'} the ${match ? 'match' : 'hand'}</h2>
    <p class="hint">You ${view.score[0]}, opponent ${view.score[1]}</p>
    <div class="calls"><button type="button" class="main" id="next">${match ? 'New match' : 'Next hand'}</button></div>`;
  $('#next').onclick = () => {
    state.score = match ? [0, 0] : view.score;
    Object.assign(state, { seat: 1 - state.seat, hand: [], events: [] });
    draw();
  };
}

const percent = p => (p <= 0 ? '0%' : p < 0.005 ? '<1%' : p > 0.995 && p < 1 ? '>99%' : `${Math.round(p * 100)}%`);

async function drawAdvice(panel, now) {
  panel.innerHTML = '<h2>Your move</h2><progress max="1" value="0" aria-label="Solving"></progress>';
  const r = await send('ask', { question: question(), name: seats().join('-') }, p => {
    if (now === turn) panel.querySelector('progress').value = p;
  }, r => {
    if (now === turn) showMoves(panel, r, panel.querySelector('progress').value);
  });
  if (now !== turn) return;
  if (r.error) return void (panel.innerHTML = `<p class="error">${r.error}</p>`);
  showMoves(panel, r);
}

function showMoves(panel, r, progress) {
  const open = panel.querySelector('details')?.open;
  const known = r.moves.map(m => m.move);
  const other = view.calls.filter(c => !known.includes(c));
  const rows = r.moves.slice().sort((a, b) => b.p - a.p || a.cost - b.cost).map(m => {
    const name = m.move === 'card' ? `${cardPicture(m.cards[0])} ${m.cards.length > 1 ? `${numberOf(m.cards[0])} (any)` : say(m.cards[0]).replace('de ', '')}` : callName(m.move);
    // Below this, differences are within the solver's error.
    const cost = m.cost >= 0.003 ? `costs ${(m.cost * 100).toFixed(1)}%` : m.p < 0.005 ? 'about equal' : '';
    return `<button type="button" class="move ${m.p < 0.005 ? 'never' : ''}" ${m.move === 'card' ? `data-card="${m.cards[0]}"` : `data-call="${m.move}"`}>
      <span class="name">${name}</span><span class="bar"><i style="width:${m.p * 100}%"></i></span>
      <span class="pct">${percent(m.p)}</span><span class="cost">${cost}</span></button>`;
  }).join('');
  panel.innerHTML = `<h2>Your move</h2><p class="hint">${r.kind === 'unknown' ? 'The solution does not cover this unusual situation.' : 'Pick what you did to continue.'}</p>
    ${progress === undefined ? '' : `<progress max="1" value="${progress}" aria-label="Solving"></progress><p class="hint">First estimate, getting more precise…</p>`}
    <div class="moves">${rows}</div>
    ${other.length ? `<div class="calls">${other.map(c => `<button type="button" data-call="${c}">${callName(c)}</button>`).join('')}</div><p class="note">Allowed, but never better than the moves above.</p>` : ''}
    <details ${open ? 'open' : ''}><summary>What your opponent may have</summary>
      <p>Average envido ${r.envido.toFixed(0)}. Chance of still holding each card:</p>
      <div class="holds">${r.holds.map((h, i) => `<div><span>${STRENGTHS[i]}</span><span>${percent(h)}</span></div>`).reverse().join('')}</div>
    </details>`;
  wire(panel);
}

// ---- Controls and links

function save() {
  const q = question();
  window.history.replaceState(null, '', state.hand.length ? `#${encodeURIComponent(q).replaceAll('%20', '+').replaceAll('%7C', '.')}` : location.pathname);
}
function restore() {
  const parts = decodeURIComponent(location.hash.slice(1).replaceAll('.', '|').replaceAll('+', ' ')).split('|');
  if (parts.length !== 5) return;
  const [m, p, seat, hand, events] = parts;
  state.seat = seat === '1' ? 1 : 0;
  state.score = state.seat === 0 ? [+m, +p] : [+p, +m];
  state.hand = hand.split(' ').filter(isCard).slice(0, 3);
  state.events = events.split(' ').filter(e => /^[a-z0-9/]+$/.test(e));
}
const score = (id, i) => {
  $(id).onchange = e => {
    state.score[i] = Math.min(29, Math.max(0, Math.round(e.target.valueAsNumber) || 0));
    draw();
  };
};
score('#mine', 0);
score('#theirs', 1);
document.querySelectorAll('input[name=seat]').forEach(r => {
  r.onchange = () => { state.seat = +r.value; state.events = []; draw(); };
});
$('#undo').onclick = () => {
  if (!state.events.length) state.hand.pop();
  // An accepted envido and the scores that follow are separate steps.
  else state.events.pop();
  draw();
};
$('#fresh').onclick = () => { state.hand = []; state.events = []; draw(); };
window.onhashchange = () => { restore(); draw(); };
restore();
draw();
