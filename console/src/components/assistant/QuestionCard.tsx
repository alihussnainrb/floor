import { MessageSquareIcon } from 'lucide-react'
import type { FormEvent } from 'react'

import { Answers } from '@/components/assistant/ToolSteps'
import {
  Questionnaire,
  QuestionnaireActions,
  QuestionnaireChoice,
  QuestionnaireChoiceDescription,
  QuestionnaireChoices,
  QuestionnaireDescription,
  QuestionnaireError,
  QuestionnaireInput,
  QuestionnaireItem,
  QuestionnaireNext,
  QuestionnairePrevious,
  QuestionnaireProgress,
  QuestionnaireSubmit,
  QuestionnaireTitle,
} from '@/components/ui/questionnaire'
import { type Answer, type Question, questionsStore } from '@/lib/questions'

/** The assistant's questions, one at a time: pick an option, or write your own. */
export function QuestionCard({ call, questions }: { call: string; questions: Question[] }) {
  function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const form = new FormData(e.currentTarget)
    const answers: Answer[] = questions.map((q) => ({
      question: q.question,
      answer: q.multiple ? form.getAll(q.name).map(String).filter(Boolean) : String(form.get(q.name) ?? '').trim(),
    }))
    questionsStore.answer(call, answers)
  }
  const many = questions.length > 1
  return (
    <section aria-label="Questions from the assistant" className="flex flex-col gap-3.5 rounded-[16px] border border-input bg-inner p-4">
      <header className="flex items-center justify-between gap-2">
        <span className="flex items-center gap-1.5 text-[12.5px] font-medium text-subtle">
          <MessageSquareIcon className="size-3.5" aria-hidden="true" />
          {many ? `${questions.length} questions` : 'A question'} for you
        </span>
        <button
          type="button"
          onClick={() => questionsStore.answer(call, null)}
          className="cursor-pointer border-0 bg-transparent p-0 text-[12.5px] text-faint hover:text-ink"
        >
          Skip
        </button>
      </header>
      <Questionnaire
        items={questions.map((q) => ({ name: q.name, required: true, choices: q.options.map((o) => ({ value: o.label })) }))}
        defaultItem={questions[0]?.name}
        shortcuts="letters"
        onSubmit={submit}
      >
        {many ? <QuestionnaireProgress /> : null}
        {questions.map((q) => (
          <QuestionnaireItem key={q.name} name={q.name} multiple={q.multiple} required>
            <QuestionnaireTitle>{q.question}</QuestionnaireTitle>
            {q.description || q.multiple ? (
              <QuestionnaireDescription>
                {[q.description, q.multiple ? 'Pick all that apply.' : ''].filter(Boolean).join(' ')}
              </QuestionnaireDescription>
            ) : null}
            <QuestionnaireChoices>
              {q.options.map((o) => (
                <QuestionnaireChoice key={o.label} value={o.label}>
                  <span className="font-medium">{o.label}</span>
                  {o.description ? <QuestionnaireChoiceDescription className="text-[13px]">{o.description}</QuestionnaireChoiceDescription> : null}
                </QuestionnaireChoice>
              ))}
              {q.other ? <QuestionnaireInput aria-label={`Another answer: ${q.question}`} placeholder="Something else…" /> : null}
            </QuestionnaireChoices>
            <QuestionnaireError />
          </QuestionnaireItem>
        ))}
        <QuestionnaireActions>
          <QuestionnairePrevious />
          <span />
          <QuestionnaireNext>Next</QuestionnaireNext>
          <QuestionnaireSubmit>Send answers</QuestionnaireSubmit>
        </QuestionnaireActions>
      </Questionnaire>
    </section>
  )
}

/** What was asked and answered, once it has been. */
export function AnsweredCard({ answers, skipped }: { answers?: Answer[]; skipped?: boolean }) {
  return (
    <div className="flex flex-col gap-2 rounded-[16px] border border-border bg-inner p-4">
      <span className="flex items-center gap-1.5 text-[12.5px] font-medium text-subtle">
        <MessageSquareIcon className="size-3.5" aria-hidden="true" />
        {skipped ? 'You skipped the questions' : 'Your answers'}
      </span>
      {answers && !skipped ? <Answers answers={answers} /> : null}
    </div>
  )
}

