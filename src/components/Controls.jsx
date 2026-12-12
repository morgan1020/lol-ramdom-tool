import React from 'react';
import { UiIcon } from './UiIcon.jsx';

export function Button({ variant = 'secondary', icon, children, className = '', type = 'button', ...props }) {
  return <button className={['btn', 'btn-' + variant, className].filter(Boolean).join(' ')} type={type} {...props}>
    {icon && <UiIcon name={icon} />}{children}
  </button>;
}

export function IconButton({ label, className = '', ...props }) {
  return <Button variant="quiet" className={'icon-button ' + className} title={label} aria-label={label} {...props} />;
}

export function Notice({ id, tone = 'info', children, action }) {
  if (!children) return null;
  return <div className={'inline-note is-' + tone} data-notice-id={id} role={tone === 'error' ? 'alert' : 'status'}>
    <UiIcon name={tone === 'success' ? 'check' : tone === 'warning' ? 'warning' : 'error'} />
    <span>{children}</span>{action}
  </div>;
}

export function OptionRow({ title, description, children }) {
  return <div className="option-row">
    <div><strong>{title}</strong>{description && <p>{description}</p>}</div>
    {children}
  </div>;
}
