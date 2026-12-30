// What the solver page and the match page share.
export const $ = s => document.querySelector(s);
export const SUITS = ['e', 'b', 'o', 'c'];
export const NUMBERS = [1, 2, 3, 4, 5, 6, 7, 10, 11, 12];
const SUIT = { e: 'de espada', b: 'de basto', o: 'de oro', c: 'de copa' };
export const RAISES = ['', 'Truco', 'Retruco', 'Vale cuatro'];

// ---- Cards

document.body.insertAdjacentHTML('afterbegin', `<svg width="0" height="0" aria-hidden="true" style="position:absolute">
  <symbol id="suit-e" viewBox="0 0 24 24"><path d="M12 1l2.4 4v10.2h4v2.6h-4.6V21a1.8 1.8 0 1 1-3.6 0v-3.2H5.6v-2.6h4V5z"/></symbol>
  <symbol id="suit-b" viewBox="0 0 24 24"><path d="M9.2 5.5C9.2 2.8 10.5 1 12.4 1s3.3 1.7 3.3 4c0 1.4-.4 2.3-.4 3.5 1.6-.9 3.2-.2 3.2 1.2 0 1.7-1.7 2.4-3.4 2.4l-.9 9.2c-.1 1-.8 1.7-1.9 1.7s-1.9-.7-2-1.7l-.6-6.3c-1.9.2-3.7-.6-3.7-2.3 0-1.5 1.7-2 3.4-1.2z"/></symbol>
  <symbol id="suit-o" viewBox="0 0 24 24"><path fill-rule="evenodd" d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20zm0 3.2a6.8 6.8 0 1 1 0 13.6 6.8 6.8 0 0 1 0-13.6zm0 2.8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z"/></symbol>
  <symbol id="suit-c" viewBox="0 0 24 24"><path d="M4 2h16v5.5c0 4-2.7 6.9-6.3 7.4V18.5c2.6.3 4.3 1.3 4.3 3.5H6c0-2.2 1.7-3.2 4.3-3.5v-3.6C6.7 14.4 4 11.5 4 7.5z"/></symbol>
</svg>`);

export const numberOf = c => +c.slice(0, -1);
export const suitOf = c => c.slice(-1);
export const say = c => `${numberOf(c)} ${SUIT[suitOf(c)]}`;
export const face = c => `<b>${numberOf(c)}</b><svg aria-hidden="true"><use href="#suit-${suitOf(c)}"/></svg>`;
export const cardButton = (c, off, extra = '') =>
  `<button type="button" class="card ${suitOf(c)} ${extra}" data-card="${c}" aria-label="${say(c)}" ${off ? 'disabled' : ''}>${face(c)}</button>`;
export const cardPicture = (c, extra = '') => `<span class="card ${suitOf(c)} ${extra}" role="img" aria-label="${say(c)}">${face(c)}</span>`;
export const isCard = e => /^\d+[eboc]$/.test(e);
export function envido(cards) {
  const worth = c => (numberOf(c) >= 10 ? 0 : numberOf(c));
  let best = Math.max(...cards.map(worth));
  cards.forEach((a, i) => cards.slice(i + 1).forEach(b => {
    if (suitOf(a) === suitOf(b)) best = Math.max(best, 20 + worth(a) + worth(b));
  }));
  return best;
}

/** What a call is named at this point; `view` is how the table looks before it. */
export const callName = (c, view) => ({
  envido: 'Envido', real: 'Real envido', falta: 'Falta envido', quiero: 'Quiero', no: 'No quiero',
  truco: RAISES[view.stake + (view.raised ? 1 : 0)],
})[c];
export const percent = p => (p <= 0 ? '0%' : p < 0.005 ? '<1%' : p > 0.995 && p < 1 ? '>99%' : `${Math.round(p * 100)}%`);

// ---- Talking to the solver

/** The part of the address that opens a question in the solver page. */
export const hash = question => `#${encodeURIComponent(question).replaceAll('%20', '+').replaceAll('%7C', '.')}`;

/** Starts a solver of its own. A newer `ask` or `stop` silently drops an older `ask`. */
export function solver(failed) {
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
  worker.onerror = failed;
  const send = (kind, extra, progress, early) => new Promise(done => {
    const id = ++last;
    waiting.set(id, { done, progress, early });
    worker.postMessage({ id, kind, ...extra });
  });
  return { send };
}
