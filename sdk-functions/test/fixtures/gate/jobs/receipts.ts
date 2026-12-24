import { job } from '@usefloor/functions'

export default job<{ to: string; fail?: boolean }>({ queue: 'receipts', concurrency: 2 }, async (j, cx) => {
  if (j.payload.fail) throw new Error('smtp down')
  await cx.messages.send({ channel: 'email', to: j.payload.to, template: 'receipt' })
})
