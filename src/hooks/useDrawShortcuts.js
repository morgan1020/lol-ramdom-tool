import { useEffect } from 'react';
import { getResultShortcutAction } from '../domain/resultShortcuts.js';

function shortcutTarget(action) {
  if (action === 'roster') {
    return document.querySelector('#player-name:enabled') ??
      document.querySelector('.remove-player:enabled') ??
      document.querySelector('.solo-draw-workspace .workspace-summary .text-button:enabled, .workspace-summary [aria-label="讀取 LoL 隊伍"]:enabled');
  }
  if (action === 'preferences') return document.querySelector('.sync-role-picker [role="combobox"]:enabled');
  if (action === 'copy') return document.querySelector('.copy-results:enabled');
  if (action === 'draw') return document.querySelector('.primary-draw:enabled');
}

export function useDrawShortcuts(enabled) {
  useEffect(() => {
    if (!enabled) return;
    function onKey(event) {
      if (event.repeat || event.isComposing || event.defaultPrevented || document.querySelector('dialog[open], [role="listbox"]')) return;
      const element = event.target;
      if (!(element instanceof Element) || element.isContentEditable || element.closest('input,select,textarea')) return;
      const action = getResultShortcutAction({
        key: event.key, step: 'result',
        isInteractiveTarget: Boolean(element.closest('button,summary,a')),
        hasModifier: event.ctrlKey || event.altKey || event.shiftKey || event.metaKey
      });
      const control = shortcutTarget(action);
      if (!control) return;
      event.preventDefault();
      if (action === 'roster') control.focus();
      else control.click();
    }
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [enabled]);
}
