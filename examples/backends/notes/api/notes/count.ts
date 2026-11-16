// /api/notes/count: how many notes there are, for anyone (a status page).
import { route } from "floor:app";

export const GET = route({ public: true }, async (cx) => {
  const row = await cx.db.one("select count(*)::int as notes from notes");
  return { notes: row.notes };
});
