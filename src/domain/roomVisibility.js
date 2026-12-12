export function roomForMember(room, memberId) {
  const member = room.members.find(entry => entry.id === memberId);
  if (member?.approved && !member.manual) {
    const { pendingMembers, drawRevision, ...snapshot } = room;
    if (memberId === room.hostId) return pendingMembers?.length ? { ...snapshot, pendingMembers } : snapshot;
    // Only the host and the device owner need a guest's pairing identity.
    return { ...snapshot, members: snapshot.members.map(entry => {
      if (entry.id === memberId || entry.id === room.hostId) return entry;
      const { deviceId, ...visible } = entry;
      return visible;
    }) };
  }
  return { roomId: room.roomId, revision: room.revision, pendingApproval: true };
}

export function roomReplyForMember(reply, room, memberId) {
  if (!reply.room || reply.room.pendingApproval) return reply;
  const currentView = roomForMember(room, memberId);
  return { ...reply, room: currentView.pendingApproval ? currentView : roomForMember(reply.room, memberId) };
}
