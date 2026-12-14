import type { Channel, MessageProvider, ProviderKind } from '@/lib/api'

// What each provider kind asks for. The server checks the same names
// (crates/notify/src/providers.rs).

export interface Setting {
  name: string
  label: string
  secret?: boolean
  required?: boolean
  placeholder?: string
  hint?: string
  choices?: { value: string; label: string }[]
  /** A key file or JSON: a text area, with a button to read it from a file. */
  file?: string
  number?: boolean
  /** Tucked under "Advanced" when adding one; kept as it is afterwards (not shown to edit). */
  advanced?: boolean
}

export interface Kind {
  channel: Channel
  label: string
  blurb: string
  /** Where its settings come from, shown beside the form. */
  steps: string[]
  settings: Setting[]
  /** Filled in for a new one. */
  defaults?: Record<string, string>
  /** What could go wrong with it, shown beside the form. */
  risk?: string
}

const fromFields: Setting[] = [
  { name: 'from_email', label: 'From address', required: true, placeholder: 'alerts@example.com', hint: 'On a domain the provider has verified.' },
  { name: 'from_name', label: 'From name', placeholder: 'Street Lights' },
  { name: 'reply_to', label: 'Reply-to', placeholder: 'support@example.com' },
]

export const KINDS: Record<ProviderKind, Kind> = {
  smtp: {
    channel: 'email',
    label: 'SMTP',
    blurb: 'Any mail server: Gmail, Microsoft 365, Mailgun, Brevo or your own.',
    steps: [
      'Take the SMTP host, port and security from your mail service’s settings.',
      'Gmail and Microsoft 365 want an app password, not your own.',
      'The From address must be one the server lets you send as.',
    ],
    defaults: { port: '587', security: 'starttls' },
    settings: [
      { name: 'host', label: 'Host', required: true, placeholder: 'smtp.example.com' },
      { name: 'port', label: 'Port', required: true, placeholder: '587', number: true },
      {
        name: 'security',
        label: 'Security',
        required: true,
        choices: [
          { value: 'starttls', label: 'STARTTLS (usually 587)' },
          { value: 'tls', label: 'TLS (usually 465)' },
          { value: 'none', label: 'None' },
        ],
      },
      { name: 'username', label: 'Username' },
      { name: 'password', label: 'Password', secret: true },
      ...fromFields,
    ],
  },
  resend: {
    channel: 'email',
    label: 'Resend',
    blurb: 'An email API for developers.',
    steps: [
      'In Resend, add and verify your sending domain under Domains.',
      'Create an API key with sending access under API Keys.',
      'Use a From address on the verified domain.',
    ],
    settings: [{ name: 'api_key', label: 'API key', secret: true, required: true, placeholder: 're_…' }, ...fromFields],
  },
  ses: {
    channel: 'email',
    label: 'Amazon SES',
    blurb: 'Amazon’s email service, in the AWS region you choose.',
    steps: [
      'Verify the sending domain in SES, in the region you’ll use.',
      'Ask AWS to move the account out of the SES sandbox to send to anyone.',
      'Create an IAM user allowed ses:SendEmail and give its access key here.',
    ],
    settings: [
      { name: 'region', label: 'Region', required: true, placeholder: 'us-east-1' },
      { name: 'access_key_id', label: 'Access key ID', required: true, placeholder: 'AKIA…' },
      { name: 'secret_access_key', label: 'Secret access key', secret: true, required: true },
      ...fromFields,
      { name: 'configuration_set', label: 'Configuration set', hint: 'For SES’s own event tracking.' },
    ],
  },
  postmark: {
    channel: 'email',
    label: 'Postmark',
    blurb: 'Transactional email with fast delivery.',
    steps: [
      'Confirm the sending domain (or the From address) in Postmark.',
      'Copy the server API token from your server’s API Tokens tab.',
    ],
    settings: [
      { name: 'server_token', label: 'Server API token', secret: true, required: true },
      ...fromFields,
      { name: 'message_stream', label: 'Message stream', placeholder: 'outbound' },
    ],
  },
  twilio: {
    channel: 'sms',
    label: 'Twilio',
    blurb: 'SMS from a Twilio number or a Messaging Service.',
    steps: [
      'Copy the Account SID and Auth token from the Twilio Console’s account info.',
      'Buy or choose a number that can send SMS, or set up a Messaging Service.',
    ],
    settings: [
      { name: 'account_sid', label: 'Account SID', required: true, placeholder: 'AC…' },
      { name: 'auth_token', label: 'Auth token', secret: true, required: true },
      { name: 'from', label: 'From number', placeholder: '+15017122661', hint: 'A Twilio number, or leave it empty and give a Messaging Service.' },
      { name: 'messaging_service_sid', label: 'Messaging Service SID', placeholder: 'MG…' },
    ],
  },
  vonage: {
    channel: 'sms',
    label: 'Vonage',
    blurb: 'SMS through Vonage’s SMS API.',
    steps: [
      'Copy the API key and secret from the Vonage API dashboard.',
      'Send from a Vonage number, or a sender name where the country allows one.',
    ],
    settings: [
      { name: 'api_key', label: 'API key', required: true },
      { name: 'api_secret', label: 'API secret', secret: true, required: true },
      { name: 'from', label: 'From', required: true, placeholder: '+447700900000', hint: 'A Vonage number, or a sender name.' },
    ],
  },
  webhook: {
    channel: 'sms',
    label: 'Your own endpoint',
    blurb: 'Any other SMS gateway, through an HTTPS endpoint of yours.',
    steps: [
      'Floor posts each SMS to the URL as JSON: id, project, channel, to and text.',
      'Each request carries a Floor-Signature header; check it with the secret Floor shows once.',
      'Answer 2xx when it’s sent, 4xx to fail it, 5xx or 429 to have it retried.',
    ],
    settings: [{ name: 'url', label: 'Endpoint URL', required: true, placeholder: 'https://sms.example.com/floor' }],
  },
  expo: {
    channel: 'push',
    label: 'Expo',
    blurb: 'Apps built with Expo, through Expo’s push service.',
    steps: [
      'Nothing is needed for most apps: Expo tokens go through as they are.',
      'With “Enhanced security for push” on in the Expo project, add an access token from expo.dev.',
    ],
    settings: [{ name: 'access_token', label: 'Access token', secret: true }],
  },
  fcm: {
    channel: 'push',
    label: 'Firebase Cloud Messaging',
    blurb: 'Android, and iOS through Firebase, with the app’s own tokens.',
    steps: [
      'In the Firebase console, open Project settings, then Service accounts.',
      'Choose Generate new private key, and give the JSON file here.',
    ],
    settings: [{ name: 'service_account', label: 'Service account key', secret: true, required: true, file: '.json' }],
  },
  apns: {
    channel: 'push',
    label: 'Apple Push Notifications',
    blurb: 'iOS apps’ own device tokens, straight to Apple.',
    steps: [
      'In Apple Developer, under Keys, create a key with Apple Push Notifications service on.',
      'Download the .p8 file (Apple gives it once) and note its Key ID.',
      'The Team ID is in Membership details; the bundle ID is the app’s.',
    ],
    defaults: { environment: 'production' },
    settings: [
      { name: 'team_id', label: 'Team ID', required: true, placeholder: 'ABCDE12345' },
      { name: 'key_id', label: 'Key ID', required: true, placeholder: 'XYZ987WVUT' },
      { name: 'bundle_id', label: 'Bundle ID', required: true, placeholder: 'com.example.app' },
      {
        name: 'environment',
        label: 'Environment',
        required: true,
        choices: [
          { value: 'production', label: 'Production (App Store, TestFlight)' },
          { value: 'sandbox', label: 'Sandbox (builds from Xcode)' },
        ],
      },
      { name: 'private_key', label: 'Auth key', secret: true, required: true, file: '.p8' },
    ],
  },
  whatsapp_cloud: {
    channel: 'whatsapp',
    label: 'WhatsApp number',
    blurb: 'A number on Meta’s WhatsApp Business Cloud API: messages out, replies and files in.',
    steps: [
      'In Meta Business Suite, make an app with the WhatsApp product, and add and register your number in WhatsApp Manager.',
      'In the app, open Use cases › WhatsApp › API Setup and pick the number: copy its phone number ID and the Messaging account ID next to it.',
      'In Business Settings › System users, add one and assign it the app, the Messaging account and the WhatsApp account (full control). Generate a token that never expires with whatsapp_business_messaging and whatsapp_business_management.',
      'The app secret is in App settings › Basic.',
      'Floor checks the token with Meta before saving, then shows the callback URL and verify token for the app’s WhatsApp › Configuration.',
    ],
    risk: 'Outside 24 hours from a person’s last message, Meta only delivers approved templates: free text is refused.',
    settings: [
      { name: 'phone_number_id', label: 'Phone number ID', required: true, placeholder: '106540352242922', hint: 'Not the phone number: the ID from WhatsApp › API Setup.' },
      {
        name: 'waba_id',
        label: 'Messaging account ID',
        required: true,
        placeholder: '102290129340398',
        hint: 'Next to the phone number ID in API Setup: the WhatsApp Business Account ID. Not the WhatsApp account’s ID from Business Settings.',
      },
      { name: 'access_token', label: 'Access token', secret: true, required: true, hint: 'A system user’s permanent token. Floor seals it and never shows it again.' },
      { name: 'app_secret', label: 'App secret', secret: true, required: true, hint: 'Floor checks each webhook’s signature with it.' },
      { name: 'purpose', label: 'Purpose', placeholder: 'Fault alerts and crew replies', hint: 'What the number is for, for whoever looks after it.' },
      {
        name: 'verify_token',
        label: 'Webhook verify token',
        hint: 'Leave it empty and Floor makes one. You paste it into the Meta app next to the callback URL.',
        advanced: true,
      },
    ],
  },
}

export interface ChannelInfo {
  channel: Channel
  title: string
  blurb: string
  to: string
  toHint: string
}

export const CHANNELS: ChannelInfo[] = [
  {
    channel: 'email',
    title: 'Email',
    blurb: 'Sign-in codes, invites, alerts and the product’s own mail. The backup takes over when the main can’t be reached.',
    to: 'you@example.com',
    toHint: 'An email address.',
  },
  {
    channel: 'sms',
    title: 'SMS',
    blurb: 'Phone sign-in codes and texts, through the main provider, then the backup.',
    to: '+923001234567',
    toHint: 'A phone number with its country code, like +923001234567.',
  },
  {
    channel: 'whatsapp',
    title: 'WhatsApp',
    blurb: 'Messages from your numbers on Meta’s WhatsApp Cloud API, and the replies. The backup number takes over when the main can’t send.',
    to: '+923001234567',
    toHint: 'A WhatsApp number with its country code, like +923001234567.',
  },
  {
    channel: 'push',
    title: 'Push',
    blurb: 'Each device’s token goes through the provider for its service.',
    to: 'user:…',
    toHint: 'user:<id> for a user’s devices, or one device’s push token.',
  },
]

export function kindsOf(channel: Channel) {
  return (Object.keys(KINDS) as ProviderKind[]).filter((k) => KINDS[k].channel === channel)
}

export function isKind(k: string | undefined): k is ProviderKind {
  return !!k && k in KINDS
}

/** What says which account it is: the From address, number, bundle or endpoint. */
export function summary(p: MessageProvider) {
  const s = p.settings
  const text = (k: string) => (s[k] == null || s[k] === '' ? '' : String(s[k]))
  switch (p.kind) {
    case 'smtp':
      return [text('from_email'), text('host') && `${text('host')}:${text('port')}`].filter(Boolean).join(' · ')
    case 'resend':
    case 'ses':
    case 'postmark':
      return [text('from_email'), text('region')].filter(Boolean).join(' · ')
    case 'twilio':
      return text('from') || text('messaging_service_sid')
    case 'vonage':
      return text('from')
    case 'webhook':
      return text('url')
    case 'fcm':
      return text('project_id')
    case 'apns':
      return [text('bundle_id'), text('environment')].filter(Boolean).join(' · ')
    case 'expo':
      return p.secrets.includes('access_token') ? 'With an access token' : 'Without an access token'
    case 'whatsapp_cloud':
      return [p.whatsapp?.display_phone_number ?? `Number ${text('phone_number_id')}`, p.whatsapp?.verified_name ?? '', text('purpose')]
        .filter(Boolean)
        .join(' · ')
  }
}

/** What a channel is called in a sentence's start or a label. */
export function channelLabel(c: Channel) {
  switch (c) {
    case 'email':
      return 'Email'
    case 'sms':
      return 'SMS'
    case 'push':
      return 'Push'
    case 'whatsapp':
      return 'WhatsApp'
  }
}

/** `+923455550977` → `+92 345 555 0977`; other countries' numbers as digits after a +. */
export function formatPhone(phone?: string | null) {
  if (!phone) return null
  const d = phone.replace(/\D/g, '')
  if (d.startsWith('92') && d.length === 12) return `+92 ${d.slice(2, 5)} ${d.slice(5, 8)} ${d.slice(8)}`
  return `+${d}`
}

/** A random signing secret, made here so it can be shown once (the server never returns it). */
export function newSigningSecret() {
  const b = new Uint8Array(24)
  crypto.getRandomValues(b)
  return `whsec_${Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('')}`
}
