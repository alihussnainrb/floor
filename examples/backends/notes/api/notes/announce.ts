// /api/notes/announce in TypeScript: a note from TypeScript, on the channel the Rust route uses.
import { HttpError, route, status } from "floor:app";

export const POST = route({ can: "notes:write" }, async (cx, req) => {
  const text: string = req.body?.text ?? "";
  if (!text.trim()) throw new HttpError(400, "say something");
  const [note] = await cx.db.query(
    "insert into notes (organization, text) values ($1, $2) returning id, text",
    cx.user.org,
    text,
  );
  await cx.publish("notes", note);
  return status(201, note);
});
