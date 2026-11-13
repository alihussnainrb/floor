#!/bin/sh
# Download the OCR models floor-ai uses (PaddleOCR, ONNX exports by RapidOCR, Apache-2.0) and
# check them against pinned SHA-256 hashes.
#   sh deploy/models/fetch-ocr.sh [folder]        # default: deploy/.data/models/ocr
set -eu

dir="${1:-deploy/.data/models/ocr}"
base="https://huggingface.co/SWHL/RapidOCR/resolve/main"
mkdir -p "$dir"

fetch() {
  path="$1"; sum="$2"; file="$dir/$(basename "$path")"
  if [ -f "$file" ] && echo "$sum  $file" | sha256sum -c - >/dev/null 2>&1; then
    echo "have $(basename "$path")"
    return
  fi
  echo "fetching $(basename "$path")"
  curl -fsSL -o "$file.part" "$base/$path"
  echo "$sum  $file.part" | sha256sum -c - >/dev/null || { echo "hash mismatch for $path" >&2; rm -f "$file.part"; exit 1; }
  mv "$file.part" "$file"
}

# Text detection (finds Latin text too) and Latin-alphabet recognition.
fetch PP-OCRv4/ch_PP-OCRv4_det_infer.onnx d2a7720d45a54257208b1e13e36a8479894cb74155a5efe29462512d42f49da9
fetch PP-OCRv3/en_PP-OCRv3_rec_infer.onnx ef7abd8bd3629ae57ea2c28b425c1bd258a871b93fd2fe7c433946ade9b5d9ea
echo "models in $dir"
