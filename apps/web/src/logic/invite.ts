/**
 * The address to open for an invite link that somebody pasted, or null if it cannot be one. The link may be for
 * another server than ours.
 */
export function inviteAddress(pasted: string): string | null {
  const link = pasted.trim();
  return /^https?:\/\/[^/?#\s]+\/join\/[^/?#\s]+\/?([?#]\S*)?$/i.test(link) ? link : null;
}
