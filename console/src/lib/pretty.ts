/** A value as the model saw it: parsed and indented when it is JSON, as it is when it isn't. */
export function pretty(text: string): { text: string; json: boolean } {
  const t = text.trim()
  if (t.startsWith('{') || t.startsWith('[')) {
    try {
      return { text: JSON.stringify(JSON.parse(t), null, 2), json: true }
    } catch {
      // cut short: shown as it came
    }
  }
  return { text, json: false }
}
