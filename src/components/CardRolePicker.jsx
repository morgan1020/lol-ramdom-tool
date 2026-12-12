import React from 'react';
import { positions } from '../domain/draw.js';
import { RoleIcon } from './RoleIcon.jsx';
import { SelectMenu } from './SelectMenu.jsx';
import { UiIcon } from './UiIcon.jsx';

export function CardRolePicker({ player, players, labels, preferences, disabled, onOpen, onChange }) {
  const main = Object.hasOwn(preferences, player.name) ? preferences[player.name] : '';
  return <SelectMenu
    className="sync-role-picker"
    menuClassName="sync-role-menu"
    label={`${labels[player.name]} 的主位偏好`}
    value={main}
    displayLabel={main ? '指定' + main : '隨機'}
    disabled={disabled} onOpen={onOpen}
    options={[{ value: '', label: '隨機', icon: <UiIcon name="shuffle" /> }, ...positions.map(role => {
      const owner = players.find(other => other.name !== player.name && preferences[other.name] === role);
      return { value: role, label: owner ? `${role}（${labels[owner.name]}）` : role, icon: <RoleIcon role={role} />, disabled: Boolean(owner) };
    })]}
    onChange={onChange}
  />;
}
