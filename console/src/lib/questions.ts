// Questions the assistant asks the operator (the `ask_questions` page tool): a few choices each,
// answered in the panel. The model waits for the answers, which it reads as plain text.

export interface QuestionOption {
  label: string
  description?: string
}

export interface Question {
  /** The form field this answer lives under. */
  name: string
  question: string
  description?: string
  options: QuestionOption[]
  multiple: boolean
  /** Whether the operator may write their own answer. */
  other: boolean
}

export interface Answer {
  question: string
  answer: string | string[]
}

const text = (v: unknown, max: number) => (typeof v === 'string' ? v.trim().slice(0, max) : '')

/** The model's questions, made safe to render: at most four, each with at most six options. */
export function normalizeQuestions(input: unknown): Question[] {
  const raw = (input as { questions?: unknown } | null)?.questions
  if (!Array.isArray(raw)) return []
  const out: Question[] = []
  for (const q of raw.slice(0, 4)) {
    const o = (q ?? {}) as Record<string, unknown>
    const question = text(o.question, 200)
    if (!question) continue
    const options: QuestionOption[] = []
    if (Array.isArray(o.options)) {
      for (const opt of o.options.slice(0, 6)) {
        const label = typeof opt === 'string' ? text(opt, 80) : text((opt as Record<string, unknown> | null)?.label, 80)
        if (!label || options.some((x) => x.label === label)) continue
        const description = typeof opt === 'string' ? '' : text((opt as Record<string, unknown>).description, 160)
        options.push(description ? { label, description } : { label })
      }
    }
    out.push({
      name: `q${out.length + 1}`,
      question,
      description: text(o.description, 240) || undefined,
      options,
      multiple: o.multiple === true,
      other: o.allow_other !== false || options.length === 0,
    })
  }
  return out
}

interface Pending {
  call: string
  questions: Question[]
  resolve: (answers: Answer[] | null) => void
}

let pending: Pending[] = []
/** What was answered this session, by call: a skipped one is `null`. */
const settled = new Map<string, Answer[] | null>()
const listeners = new Set<() => void>()

function emit() {
  for (const l of listeners) l()
}

export const questionsStore = {
  subscribe(l: () => void) {
    listeners.add(l)
    return () => {
      listeners.delete(l)
    }
  },
  snapshot: () => pending,
  /** What the operator answered to this call, if they did so in this tab. */
  answered: (call: string) => settled.get(call),
  /** Show the questions and wait for the operator: their answers, or `null` when they skip. */
  ask(call: string, questions: Question[], signal: AbortSignal): Promise<Answer[] | null> {
    return new Promise((resolve) => {
      const done = (answers: Answer[] | null) => {
        pending = pending.filter((p) => p.call !== call)
        settled.set(call, answers)
        emit()
        resolve(answers)
      }
      if (signal.aborted) return done(null)
      signal.addEventListener('abort', () => done(null), { once: true })
      pending = [...pending, { call, questions, resolve: done }]
      emit()
    })
  },
  answer(call: string, answers: Answer[] | null) {
    pending.find((p) => p.call === call)?.resolve(answers)
  },
}
