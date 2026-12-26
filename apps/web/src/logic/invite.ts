/**
 * The address to open for an invite link that somebody pasted, or null if it cannot be one. The link may be for
 * another server than ours, but only for one of this kind: those make invites of 64 hex digits, and before that made
 * them of 32. So a link that was cut off on the way is found out here.
 */
export function inviteAddress(pasted: string): string | null {
  const link = pasted.trim();
  const invite = /^https?:\/\/[^/?#\s]+\/join\/([^/?#\s]+)\/?(?:[?#]\S*)?$/i.exec(link)?.[1] ?? "";
  return /^(?:[0-9a-f]{64}|[0-9a-f]{32})$/.test(invite) ? link : null;
}
