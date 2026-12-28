// Client-side mirrors of crates/core/src/validate.rs, so forms can flag mistakes before
// submitting. floord still validates everything.

export function slugError(s: string): string | null {
  if (!/^[a-z][a-z0-9-]{0,30}[a-z0-9]$/.test(s)) {
    return "2–32 characters: a–z, 0–9 and '-', starting with a letter and not ending with '-'."
  }
  return null
}

export function hostnameError(h: string): string | null {
  const label = /^(?!-)[a-z0-9-]{1,63}(?<!-)$/
  const parts = h.split('.')
  if (h.length > 253 || parts.length < 2 || !parts.every((p) => label.test(p))) {
    return `"${h}" isn't a valid hostname. Use a lowercase name like app.example.com.`
  }
  return null
}

export function secretNameError(s: string): string | null {
  if (!/^[A-Z][A-Z0-9_]{0,63}$/.test(s)) {
    return 'UPPER_SNAKE_CASE, up to 64 characters, starting with a letter.'
  }
  return null
}

/** The hostname in what someone typed or pasted: `https://App.example.com/login` is `app.example.com`. */
export function pastedHostname(raw: string): string {
  const s = raw.trim()
  if (/\s/.test(s)) return s.toLowerCase()
  try {
    // Also turns letters DNS doesn't have (`münchen.de`) into the ones it does.
    return new URL(s.includes('://') ? s : `https://${s}`).hostname.replace(/\.$/, '')
  } catch {
    return s.toLowerCase()
  }
}
