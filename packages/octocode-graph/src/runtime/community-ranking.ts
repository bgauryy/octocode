import type { Community } from './types.ts';

/** A single pass over stored memberships. Break ties just as the community query does. */
export function rankedCommunities(
  communities: Community[],
  rank: (id: string) => number
) {
  return communities
    .filter(c => c.size > 1 && c.members.length)
    .map(c => {
      let lead = c.members[0],
        best = -Infinity,
        totalRank = 0;
      for (const id of c.members) {
        const score = rank(id);
        totalRank += score;
        if (score > best || (score === best && id < lead)) {
          best = score;
          lead = id;
        }
      }
      return { ...c, pagerank: totalRank, lead };
    })
    .toSorted((a, b) => b.pagerank - a.pagerank || a.id - b.id);
}
