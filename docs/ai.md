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
  - `openai/<model>` goes to the OpenAI-compatible endpoint in `[ai] openai_base_url` (OpenAI,
    Groq, a local Ollama…).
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
  `floor secrets put sac ANTHROPIC_API_KEY …` (or `OPENAI_API_KEY`). Its requests then use and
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

## Configuration

```toml
[ai]
anthropic_api_key = "…"        # or FLOORD_AI__ANTHROPIC_API_KEY
# anthropic_base_url = "https://api.anthropic.com"
# openai_api_key = "…"
# openai_base_url = "https://api.groq.com/openai/v1"
# default_model = "claude-opus-5-5"
# fallbacks = true
ocr_url = "http://127.0.0.1:8090"
ocr_token = "…"                # the worker's FLOOR_AI_TOKEN
```

## Not built yet

- **Streaming replies.** Chat answers in one piece.
- **Workers calling models.** The `inlights:floor` WIT has no AI interface yet; workers use
  `http::fetch` to Floor's API meanwhile.
- **Tools and structured output** through the gateway, and prompt caching controls.
- **Packaging.** No container image for `floor-ai` yet; run the binary next to floord.
- **Console screen**: AI usage has no design yet.
