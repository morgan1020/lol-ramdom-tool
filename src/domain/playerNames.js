// Display only. Never use these labels as storage keys or client account identifiers.
export function displayPlayerName(name) {
  const text = String(name || '');
  const separator = text.lastIndexOf('#');
  return separator > 0 && separator < text.length - 1 ? text.slice(0, separator) : text;
}

export function createPlayerLabels(names) {
  const counts = new Map();
  for (const name of names) {
    const display = displayPlayerName(name);
    counts.set(display, (counts.get(display) || 0) + 1);
  }
  const seen = new Map();
  const reserved = new Set(counts.keys());
  return Object.fromEntries(names.map((name) => {
    const display = displayPlayerName(name);
    if (counts.get(display) === 1) return [name, display];
    let number = (seen.get(display) || 0) + 1;
    while (reserved.has(`${display} · ${number}`)) number += 1;
    seen.set(display, number);
    return [name, `${display} · ${number}`];
  }));
}

// Explain a same-name substitution without displaying account tags.
export function rosterReviewNames(previous, next) {
  const outgoing = new Set(previous.filter(id => !next.includes(id)).map(displayPlayerName));
  const labels = createPlayerLabels(next);
  return next.map(id => !previous.includes(id) && outgoing.has(displayPlayerName(id))
    ? labels[id] + '（同名換人）' : labels[id]).join('、');
}
