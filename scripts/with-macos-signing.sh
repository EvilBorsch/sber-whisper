#!/usr/bin/env bash
# Запускает команду сборки с постоянным самоподписанным сертификатом:
#   scripts/with-macos-signing.sh npx tauri build --bundles app
# macOS привязывает доступы к подписи. С одним и тем же сертификатом микрофон и Универсальный доступ
# переживают обновления, со случайной подписью их пришлось бы выдавать заново после каждой сборки.
# Сертификат создаётся при первом запуске и лежит в отдельной связке ключей, чтобы сборка не спрашивала пароль.
set -euo pipefail

IDENTITY="Sber Whisper Signing"
KEYS_DIR="${HOME}/.tauri"
KEYCHAIN="${KEYS_DIR}/sber-whisper-signing.keychain-db"
PASSWORD_FILE="${KEYS_DIR}/sber-whisper-signing.password"

# Скобки вместо фигурных: функция выполняется в подоболочке, и временные файлы удаляются при любом исходе.
create_certificate() (
  tmp="$(mktemp -d)"
  trap 'rm -rf "${tmp}"' EXIT
  mkdir -p "${KEYS_DIR}"
  chmod 700 "${KEYS_DIR}"
  password="$(/usr/bin/openssl rand -hex 24)"
  # Готовая связка появляется на своём месте последней: если шаг не удался, следующий запуск начнёт сначала.
  draft="${tmp}/signing.keychain-db"

  cat > "${tmp}/cert.cnf" <<CNF
[req]
distinguished_name = subject
x509_extensions = code_signing
prompt = no
[subject]
CN = ${IDENTITY}
[code_signing]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
CNF
  /usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -days 7300 -config "${tmp}/cert.cnf" \
    -keyout "${tmp}/key.pem" -out "${tmp}/cert.pem" 2>/dev/null
  /usr/bin/openssl pkcs12 -export -inkey "${tmp}/key.pem" -in "${tmp}/cert.pem" \
    -name "${IDENTITY}" -out "${tmp}/identity.p12" -passout "pass:${password}"

  security create-keychain -p "${password}" "${draft}"
  security set-keychain-settings "${draft}"
  security import "${tmp}/identity.p12" -k "${draft}" -P "${password}" -T /usr/bin/codesign >/dev/null
  # Без этого codesign всё равно показал бы окно с запросом пароля.
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "${password}" "${draft}" >/dev/null
  (umask 077 && echo "${password}" > "${PASSWORD_FILE}")
  mv "${draft}" "${KEYCHAIN}"
  echo "Created signing certificate in ${KEYCHAIN}. Back up ${KEYS_DIR}."
)

# codesign ищет сертификат только в списке поиска связок, поэтому добавляем свою на время сборки.
# Список запоминаем до создания связки: оно тоже его меняет.
SEARCH_LIST=()
while IFS= read -r keychain; do
  [[ "${keychain}" == "${KEYCHAIN}" ]] || SEARCH_LIST+=("${keychain}")
done < <(security list-keychains -d user | sed -E 's/^ *"(.*)"$/\1/')
trap 'security list-keychains -d user -s "${SEARCH_LIST[@]}"' EXIT

if [[ ! -f "${KEYCHAIN}" ]]; then
  create_certificate
fi
security unlock-keychain -p "$(cat "${PASSWORD_FILE}")" "${KEYCHAIN}"

security list-keychains -d user -s "${SEARCH_LIST[@]}" "${KEYCHAIN}"

APPLE_SIGNING_IDENTITY="${IDENTITY}" "$@"
