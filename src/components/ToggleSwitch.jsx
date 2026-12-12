import React from 'react';
import { UiIcon } from './UiIcon.jsx';

export function ToggleSwitch({ enabled, disabled, unavailable = false, label, caption, onToggle }) {
  return <button className="toggle-switch" type="button" role="switch" aria-checked={Boolean(enabled)} aria-label={label}
    title={unavailable ? '請先設定傳送位置' : (enabled ? '關閉' : '開啟') + label}
    disabled={disabled || unavailable} onClick={() => onToggle(!enabled)}>
    {caption && <span aria-hidden="true">{caption}</span>}
    <span className="switch-track" aria-hidden="true"><span><UiIcon name={enabled ? 'check' : 'close'} /></span></span>
  </button>;
}
