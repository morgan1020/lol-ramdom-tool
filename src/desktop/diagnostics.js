import { appendFileSync, mkdirSync, renameSync, statSync } from 'node:fs';
import path from 'node:path';

const events = new Set(['connection', 'lobby', 'follow', 'connect', 'disconnect', 'draw', 'report-apply', 'apply', 'result']);
const outcomes = new Set(['connecting', 'connected', 'reconnecting', 'disconnected', 'ok', 'error', 'failed', 'blocked', 'applied', 'manual', 'unchanged', 'received']);
const stages = new Set(['authorization', 'validate', 'discover', 'lobby', 'account', 'roster', 'preferences',
  'phase', 'consent', 'write', 'readback', 'verify', 'verified']);

// Only fixed labels and bounded numbers may reach disk. Never serialize IPC data or errors.
export function createDiagnostics(directory, { limit = 128 * 1024 } = {}) {
  const file = path.join(directory, 'diagnostics.jsonl');
  return (event, outcome, { stage, size, elapsed, status } = {}) => {
    if (!events.has(event) || !outcomes.has(outcome)) return;
    try {
      const row = { at: new Date().toISOString(), event, outcome };
      if (stages.has(stage)) row.stage = stage;
      if (Number.isInteger(size) && size >= 1 && size <= 5) row.players = size;
      if (Number.isFinite(elapsed)) row.ms = Math.min(3600000, Math.max(0, Math.round(elapsed)));
      if (Number.isInteger(status) && status >= 100 && status <= 599) row.http = status;
      const line = JSON.stringify(row) + '\n';
      const bytes = statSync(file, { throwIfNoEntry: false })?.size;
      if (bytes === undefined) mkdirSync(directory, { recursive: true });
      else if (bytes + Buffer.byteLength(line) > limit) renameSync(file, path.join(directory, 'diagnostics.previous.jsonl'));
      appendFileSync(file, line, { mode: 0o600 });
    } catch { /* A full or unavailable disk must not change a game operation. */ }
  };
}
