# AI: hosted models and OCR

Projects reach hosted language models and OCR through Floor, which handles three things:
- **Keys:** a project's own, or floord's.
- **Limits:** tokens and images per month.
- **Usage:** every request recorded, with its tokens, time and caller.

Inference on camera feeds stays on the devices (DeepStream, NCNN); models for them are shipped as
releases ([releases.md](releases.md)).

## Asking a model

```http
POST /v1/projects/sac/ai/chat
{ "system": "Answer in one sentence for a guard.",
  "messages": [{ "role": "user", "content": "Why did gate 2 refuse LEB 1234?" }],
  "max_tokens": 500, "effort": "low" }

→ { "text": "…", "model": "claude-opus-5-5", "provider": "anthropic", "stop_reason": "end_turn",
    "usage": { "input_tokens": 42, "output_tokens": 18 }, "ms": 1840 }
```

```bash
floor ai ask sac "Summarise yesterday's gate faults" --effort low
```

- **Models**:
  - `claude-opus-5-5` is the default (`[ai] default_model`); any `claude-…` model goes to
    Anthropic.
  - `anthropic/<model>` goes to the Anthropic Messages API in `[ai] anthropic_base_url` under
    that name: an Anthropic-compatible endpoint serving another model.
  - `openai/<model>` goes to the OpenAI-compatible Chat Completions endpoint in
    `[ai] openai_base_url` (OpenAI, Groq, OpenRouter, a local Ollama or vLLM…).
- **Messages**: `user` and `assistant` turns in order. Instructions go in `system`.
- **`effort`** (Claude): `low`, `medium`, `high`, `xhigh`, `max`. It trades depth against
  tokens; left out, the model's own default applies. `max_tokens` defaults to 4096 (at most
  32000).
- **Refusals**: Claude requests ask Anthropic to fall back to another model when one declines
  (`fallbacks: "default"`, turned off with `[ai] fallbacks = false`). The reply's `model` names
  whichever model answered.
- **Errors**:
  - The provider rate limiting → `429`.
  - A bad key or request → `422` with the provider's message.
  - The provider unreachable or failing → `502`.

Requests go through [Rig](https://rig.rs) (`rig-core`), so adding another provider Rig supports
is a small change.

## Reading text in images

```bash
floor ai ocr sac gate2-frame.jpg
```

```http
POST /v1/projects/sac/ai/ocr          (the image as the body: PNG, JPEG, WebP or BMP, ≤ 16 MB)
→ { "text": "LEB 1234", "width": 420, "height": 130, "ms": 120,
    "lines": [{ "text": "LEB", "confidence": 0.99, "box": [41, 39, 174, 89] },
              { "text": "1234", "confidence": 1.0, "box": [162, 39, 330, 89] }] }
```

- **Engine.** OCR runs in **`floor-ai`**, a separate process, so ONNX Runtime and its memory
  stay out of floord. It uses PaddleOCR models (Apache-2.0, ONNX exports by RapidOCR): PP-OCRv4
  text detection, which finds Latin text too, and PP-OCRv3 Latin recognition (letters, digits,
  punctuation). That suits plates, labels, meters and notices photographed straight on. It
  doesn't straighten rotated text and doesn't read Urdu.
- **Output.** `text` joins boxes on one row with spaces and rows with newlines. Each box keeps
  its confidence; lines below 0.5 are dropped.
- **Speed.** About 0.1 s for a plate and 0.5 s for a page of text on a laptop CPU, in a debug
  build.
- **Camera frames.** A camera snapshot (`GET …/media/cameras/{name}/snapshot`) can be sent
  straight to OCR.

Running the worker:

```bash
sh deploy/models/fetch-ocr.sh /var/lib/floor/models/ocr     # ~14 MB, hashes pinned
floor-ai serve --models /var/lib/floor/models/ocr --listen 127.0.0.1:8090 --token "$FLOOR_AI_TOKEN"
floor-ai read plate.jpg --models /var/lib/floor/models/ocr   # try one image
```

The ONNX Runtime library is fetched when `floor-ai` is built and copied next to the binary; ship
it with the binary.

## Keys

- **A project's own key.** A project with its own provider account sets a secret:
  `floor secrets set sac ANTHROPIC_API_KEY …` (or `OPENAI_API_KEY`). Its requests then use and
  bill that key.
- **floord's key.** Without one, floord's key from the config is used.
- **No key.** If neither exists, the request is refused before anything is sent.

## Usage and limits

```bash
floor ai usage sac                       # last 30 days by model, and this month against limits
floor ai limits sac --tokens 2000000 --images 20000
floor ai status
```

- **What's recorded.** Every request that reached a provider or the worker, with its tokens,
  images, time, outcome and caller. Requests refused earlier, for a bad model or no key, aren't
  counted.
- **Limits.** They count per calendar month (UTC). Once one is reached, requests answer `429`.
- **Metrics.** `floor_ai_requests_total{kind,model,ok}` and `floor_ai_tokens_total{model}`.

## The console's assistant

The console's assistant answers with `[ai] default_model` on floord's own key (projects' keys
never pay for it). The model's name picks the API, as above:

| `default_model` | API | Key (in `/etc/floor/floord.env`) | Address (`[ai]` in `floord.toml`) |
|---|---|---|---|
| `claude-opus-5-5`, any `claude-…` | Anthropic Messages | `FLOORD_AI__ANTHROPIC_API_KEY` | `anthropic_base_url` |
| `anthropic/<model>` | Anthropic Messages | `FLOORD_AI__ANTHROPIC_API_KEY` | `anthropic_base_url` |
| `openai/<model>` | OpenAI Chat Completions | `FLOORD_AI__OPENAI_API_KEY` | `openai_base_url` |

- **Tools and streaming** work on both APIs: the endpoint must support tool (function) calling
  and streamed replies.
- **Anthropic only:** extended thinking (medium effort), prompt caching and refusal fallbacks are
  asked for only on the Anthropic API. OpenAI-compatible endpoints get a plain request.
- **Reply length:** each reply may use `[ai] assistant_max_tokens` tokens (16,000 unless set),
  reasoning included. A model that always reasons first wants more: with SubQ Savant, a reply
  that runs out returns cut off or empty. Some older OpenAI-compatible models refuse more than
  about 16,000.
- **No key:** the console says which variable to set and the address it would call;
  `GET /v1/assistant` answers `enabled`, `model`, `provider` (`anthropic` or `openai`) and, when
  it's off, `reason`.

### Working in the console

Besides looking things up, the assistant works the console itself, in the operator's own
browser, as them. The console gives it three page tools from the UI SDK's agent bridge
(`snapshot`, `query` and `act`: read the page's controls, find a control or a list's items, fill
and press controls by their label), `navigate` (go to a page by its name or path) and
`ask_questions` (a questionnaire the operator answers, for a decision or a missing detail). The
console sends their definitions with each question (`ui_tools` on `POST /v1/assistant/conversations`
and `…/messages`); floord keeps only those five names, and the model asks for them like any tool.

- **Where they run.** In the page. The turn waits while the console runs a call (`done` with
  `waiting: true`), then the console posts what happened to
  `POST /v1/assistant/conversations/{id}/ui-calls/{call}` (`{ ok, result, cancelled? }`), which
  streams the rest of the turn. A call needs the console open: if it closes, the call stays
  pending, and the next question cancels it.
- **What needs the operator.** Moving around and filling fields don't. Pressing a button that saves,
  creates, deletes or sends, or turning a switch, shows an approval card in the panel first; a
  control marked `data-agent-confirm` always does. `data-agent-secret` keeps a value from the
  assistant, and `data-agent-hidden` keeps a part of the page from it. Changes land in the audit log
  as the operator's own, from the console.
- **Stored.** Each call is kept with its input and result in `assistant.ui_calls`, and shows in
  the conversation as a line ("Set “Project name” to “Atlas”").

For example, OpenAI's own API, or a local Ollama:

```bash
# /etc/floor/floord.env
FLOORD_AI__OPENAI_API_KEY=sk-…
```

```toml
# /etc/floor/floord.toml
[ai]
default_model = "openai/gpt-5"
# openai_base_url = "http://127.0.0.1:11434/v1"   # Ollama; any key works
```

SubQ Savant, which always reasons before it answers:

```toml
[ai]
openai_base_url = "https://api.subq.ai/v1"
default_model = "openai/subq-savant-latest"
assistant_max_tokens = 64000
```

Then `sudo systemctl restart floord`.

## Configuration

Keys are secrets: put them in `/etc/floor/floord.env`, not in `floord.toml`.

```bash
# /etc/floor/floord.env
FLOORD_AI__ANTHROPIC_API_KEY=sk-ant-…
# FLOORD_AI__OPENAI_API_KEY=sk-…
```

```toml
# /etc/floor/floord.toml
[ai]
# anthropic_base_url = "https://api.anthropic.com"
# openai_base_url = "https://api.groq.com/openai/v1"
# default_model = "claude-opus-5-5"     # or anthropic/<model>, openai/<model>
# fallbacks = true
# assistant_max_tokens = 16000         # the assistant's reply, reasoning included
ocr_url = "http://127.0.0.1:8090"
ocr_token = "…"                # the worker's FLOOR_AI_TOKEN (FLOORD_AI__OCR_TOKEN)
```

## Not built yet

- **Streaming replies.** Chat answers in one piece.
- **Tools and structured output** through the gateway, and prompt caching controls.
- **Packaging.** No container image for `floor-ai` yet; run the binary next to floord.
- **Console screen**: AI usage has no design yet.
