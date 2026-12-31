#!/usr/bin/env bash
set -euo pipefail

# Pinned Freedoom release (matches THIRD_PARTY_NOTICES.md)
FREEDOOM_VERSION="0.13.0"
FREEDOOM_TAG="v${FREEDOOM_VERSION}"
FREEDOOM_ZIP="freedoom-${FREEDOOM_VERSION}.zip"
FREEDOOM_CHECKSUM="freedoom-${FREEDOOM_VERSION}-CHECKSUM"
BASE_URL="https://github.com/freedoom/freedoom/releases/download/${FREEDOOM_TAG}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
OUT_DIR="${REPO_ROOT}/assets/freedoom"

mkdir -p "${OUT_DIR}"

if [[ -f "${OUT_DIR}/freedoom1.wad" && -f "${OUT_DIR}/freedoom2.wad" ]]; then
  echo "Freedoom ${FREEDOOM_TAG} IWADs already present in ${OUT_DIR}"
  exit 0
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT

echo "Downloading ${FREEDOOM_ZIP} and checksum from ${BASE_URL}..."
curl -fL --retry 3 -o "${TMP_DIR}/${FREEDOOM_ZIP}" "${BASE_URL}/${FREEDOOM_ZIP}"
curl -fL --retry 3 -o "${TMP_DIR}/${FREEDOOM_CHECKSUM}" "${BASE_URL}/${FREEDOOM_CHECKSUM}"

EXPECTED_SHA="$(grep -F "(${FREEDOOM_ZIP})" "${TMP_DIR}/${FREEDOOM_CHECKSUM}" | sed -n 's/.*= *\([0-9a-fA-F]\{40,64\}\).*/\1/p' | head -n1)"
if [[ -z "${EXPECTED_SHA}" ]]; then
  EXPECTED_SHA="$(grep -E "${FREEDOOM_ZIP}\$" "${TMP_DIR}/${FREEDOOM_CHECKSUM}" | awk '{print $1}' | head -n1)"
fi
if [[ -z "${EXPECTED_SHA}" ]]; then
  echo "Error: could not locate ${FREEDOOM_ZIP} in ${FREEDOOM_CHECKSUM}; contents:" >&2
  cat "${TMP_DIR}/${FREEDOOM_CHECKSUM}" >&2
  exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
  ACTUAL_SHA="$(sha256sum "${TMP_DIR}/${FREEDOOM_ZIP}" | awk '{print $1}')"
elif command -v shasum >/dev/null 2>&1; then
  ACTUAL_SHA="$(shasum -a 256 "${TMP_DIR}/${FREEDOOM_ZIP}" | awk '{print $1}')"
else
  echo "Error: neither sha256sum nor shasum found." >&2
  exit 1
fi

# Note: Freedoom 0.13.0 CHECKSUM may use SHA-1 (40 hex) or SHA-256 (64 hex).
if [[ "${#EXPECTED_SHA}" -eq 40 ]]; then
  if command -v sha1sum >/dev/null 2>&1; then
    ACTUAL_SHA="$(sha1sum "${TMP_DIR}/${FREEDOOM_ZIP}" | awk '{print $1}')"
  else
    ACTUAL_SHA="$(shasum -a 1 "${TMP_DIR}/${FREEDOOM_ZIP}" | awk '{print $1}')"
  fi
fi

if [[ "${ACTUAL_SHA}" != "${EXPECTED_SHA}" ]]; then
  echo "Checksum mismatch! Expected ${EXPECTED_SHA}, got ${ACTUAL_SHA}" >&2
  exit 1
fi
echo "Checksum verified (${ACTUAL_SHA})."

unzip -o -j "${TMP_DIR}/${FREEDOOM_ZIP}" \
  "freedoom-${FREEDOOM_VERSION}/freedoom1.wad" \
  "freedoom-${FREEDOOM_VERSION}/freedoom2.wad" \
  "freedoom-${FREEDOOM_VERSION}/COPYING.txt" \
  -d "${OUT_DIR}"

echo "Extracted Freedoom IWADs into ${OUT_DIR}:"
ls -lh "${OUT_DIR}"
