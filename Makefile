ifeq ($(OS),Windows_NT)
  PYTHON := python
  REQUIREMENTS := python/requirements-windows.txt
  COPY_SCRIPT := powershell -ExecutionPolicy Bypass -File scripts/copy-artifacts.ps1
  CLEAN_CMD := powershell -Command "if (Test-Path dist) { Remove-Item -Recurse -Force dist }; if (Test-Path node_modules) { Remove-Item -Recurse -Force node_modules }; if (Test-Path src-tauri/target) { Remove-Item -Recurse -Force src-tauri/target }"
else
  UNAME_S := $(shell uname -s)
  PYTHON := $(shell command -v python3.12 || command -v python3.11 || command -v python3)
  REQUIREMENTS := python/requirements.txt
  COPY_SCRIPT := bash scripts/copy-artifacts.sh
  CLEAN_CMD := rm -rf dist node_modules src-tauri/target
endif

# Тесты sidecar используют venv сборки, если он уже создан.
TEST_PYTHON := $(firstword $(wildcard python/.venv-sidecar/bin/python python/.venv-sidecar/Scripts/python.exe) $(PYTHON))

.PHONY: setup dev release release-win release-win-portable release-mac release-linux publish clean test

setup:
	npm install
	$(PYTHON) -m pip install -r $(REQUIREMENTS)

dev:
	npm run tauri dev

release:
ifeq ($(OS),Windows_NT)
	$(MAKE) release-win
else ifeq ($(UNAME_S),Darwin)
	$(MAKE) release-mac
else
	$(MAKE) release-linux
endif

release-win:
	cmd /c scripts\\windows-tauri-build.cmd

release-win-portable:
	cmd /c scripts\\windows-build-portable.cmd

release-mac:
	bash scripts/build-sidecar.sh
	bash scripts/with-macos-signing.sh npm run tauri build -- --bundles dmg
	$(COPY_SCRIPT) macos

release-linux:
	bash scripts/build-sidecar.sh
	npm run tauri build -- --bundles appimage,deb
	$(COPY_SCRIPT) linux

# Собирает версию для текущей ОС и выкладывает её в GitHub Releases, откуда обновляются приложения.
publish:
	npm run release:publish -- $(NOTES)

test:
	npm run test
	$(TEST_PYTHON) -m unittest tests/python/test_sidecar.py
	cd src-tauri/core && cargo test
	cd src-tauri && cargo test

clean:
	$(CLEAN_CMD)
