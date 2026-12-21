import React, { useLayoutEffect, useRef, useId } from 'react';
import { Button, IconButton } from './Controls.jsx';

export function ModalFrame({ title, open = true, onClose, children, className = '', footer, busy = false }) {
  const labelId = useId();
  const ref = useRef(null);
  useLayoutEffect(() => {
    const dialog = ref.current;
    if (!open) return;
    const focused = document.activeElement;
    const origin = focused?.closest('.app-select')?.querySelector('[role="combobox"]') || focused;
    dialog.showModal();
    return () => {
      dialog.close();
      if (origin?.isConnected && !origin.disabled) origin.focus({ preventScroll: true });
    };
  }, [open]);

  function dismiss() { if (!busy) onClose(); }
  return <dialog ref={ref} className={'dialog-layer ' + className} aria-labelledby={labelId}
    onKeyDown={event => {
      // Consume Escape in the top dialog before Chromium dismisses stacked dialogs.
      if (event.key !== 'Escape' || event.defaultPrevented || event.currentTarget.querySelector('[role=listbox]')) return;
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) dismiss();
    }}
    onCancel={event => { event.preventDefault(); dismiss(); }}
    onClick={event => { if (event.target === event.currentTarget) dismiss(); }}>
    {open && <div className="dialog-content">
      <header className="dialog-header">
        <h2 id={labelId}>{title}</h2>
        <IconButton icon="close" label={'關閉' + title} disabled={busy} onClick={dismiss} />
      </header>
      <div className="dialog-body">{children}</div>
      {footer && <footer className="dialog-footer">{footer}</footer>}
    </div>}
  </dialog>;
}

export function ConfirmDialog({ title, children, confirm, onConfirm, onCancel, busy, error, cancel = '取消', variant = 'danger' }) {
  return <ModalFrame title={title} onClose={onCancel} className="confirm-dialog" busy={busy}
    footer={<>
      <Button onClick={onCancel} disabled={busy} autoFocus>{cancel}</Button>
      <Button variant={variant} onClick={onConfirm} disabled={busy}>{confirm}</Button>
    </>}>
    <p>{children}</p>
    {error && <p className="error-text" role="alert">{error}</p>}
  </ModalFrame>;
}

export function navigateTabs(event) {
  if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
  const tabs = [...event.currentTarget.querySelectorAll('[role="tab"]:not(:disabled)')];
  const current = tabs.indexOf(document.activeElement);
  if (current < 0) return;
  event.preventDefault();
  const next = event.key === 'Home' ? 0 : event.key === 'End' ? tabs.length - 1
    : (current + (event.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length;
  tabs[next]?.focus();
  tabs[next]?.click();
}
