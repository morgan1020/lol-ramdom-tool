export function roomForMember(room, memberId) {
  const member = room.members.find(entry => entry.id === memberId);
  if (member?.approved && !member.manual) {
    const { pendingMembers, drawRevision, resultReaders, group, ...snapshot } = room;
    if (memberId === room.hostId) return pendingMembers?.length ? { ...snapshot, pendingMembers } : snapshot;
    // Retain read-only history for the original participants after a team change.
    if (snapshot.result?.archived && !resultReaders?.includes(memberId)) snapshot.result = null;
    // Only the host and the device owner need a guest's pairing identity.
    return { ...snapshot, members: snapshot.members.map(entry => {
      if (entry.id === memberId || entry.id === room.hostId) return entry;
      const { deviceId, ...visible } = entry;
      return visible;
    }) };
  }
  return { roomId: room.roomId, revision: room.revision, pendingApproval: true, ...(room.protocol ? { protocol: 2 } : {}) };
}

export function roomReplyForMember(reply, room, memberId) {
  if (!reply.room || reply.room.pendingApproval) return reply;
  const currentView = roomForMember(room, memberId);
  // Cached replies were already filtered for this session at send time.
  return currentView.pendingApproval ? { ...reply, room: currentView } : reply;
}
