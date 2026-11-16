// /api/notes/summary in TypeScript: the same table the Rust route writes, read through the
// backend's own database pool.
import { route } from "floor:app";

interface Summary {
  notes: number;
  longest: string | null;
  mine: boolean;
}

export const GET = route({ can: "notes:read" }, async (cx): Promise<Summary> => {
  const row = await cx.db.one(
    `select count(*)::int as notes, (select text from notes where organization = $1
       order by length(text) desc limit 1) as longest
       from notes where organization = $1`,
    cx.user.org,
  );
  return { notes: row.notes, longest: row.longest, mine: await cx.can("notes:write") };
});
