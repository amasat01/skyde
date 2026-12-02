PY := .venv/bin/python

PRETTIER := tools/format/node_modules/.bin/prettier --config tools/format/.prettierrc.json --ignore-path tools/format/.prettierignore
# plugin page files join the checks from the first one that exists (prettier errors on a pattern with no match)
PLUGIN_GLOBS := plugins/*/page/*.js plugins/*/page/*.css plugins/*/tests/*.mjs
WEB_GLOBS := frontend/*.js frontend/*.css frontend/*.html tools/*.mjs tests/js/*.mjs $(foreach g,$(PLUGIN_GLOBS),$(if $(wildcard $g),$g))
WEB := $(patsubst %,'%',$(WEB_GLOBS))

venv:
	python3 -m venv .venv && .venv/bin/pip install -r requirements.txt

dev:  # pinned test-speed, format and type tools (pytest-xdist, ruff, prettier, tsc, pyright), and the vendored
	# packages whose own types the page's type check reads (tools/vendor)
	.venv/bin/pip install -r requirements-dev.txt && cd tools/format && npm ci && cd ../vendor && npm ci

format:  # rewrite Python (ruff) and frontend/node sources (prettier)
	$(PY) -m ruff check --select I --fix -q . && $(PY) -m ruff format .
	$(PRETTIER) --write $(WEB)

# Prettier does not wrap comments or long strings, so the width of 100 is also held by this script:
# it prints file:line for every line over 100 columns (characters, as prettier counts them).
define WIDTH_CHECK
import sys
bad = [f"{f}:{n}: over 100 columns" for f in sys.argv[1:]
       for n, line in enumerate(open(f, encoding="utf-8"), 1) if len(line.rstrip("\n")) > 100]
sys.exit("\n".join(bad) or 0)
endef
export WIDTH_CHECK

format-check:  # fail on drift
	$(PY) -m ruff format --check . && $(PY) -m ruff check .
	$(PRETTIER) --check $(WEB)
	@$(PY) -c "$$WIDTH_CHECK" $(wildcard $(WEB_GLOBS))

type-check:  # relaxed: tsc --checkJs over the page (JSDoc), pyright basic over the plugins
	tools/format/node_modules/.bin/tsc -p tsconfig.json
	tools/format/node_modules/.bin/pyright

vendor:  # rebuild frontend/vendor/ (and plugins/slides/page/vendor/) from tools/vendor (needs network for npm ci)
	cd tools/vendor && npm ci && npm run build

test-fast: host  # host-level, agent and node tests (no browser)
	$(PY) -m pytest -q -n 4 tests/host tests/agent tests/js

.PHONY: native host app-resources app-icon app-bundle  # the folder native/ would otherwise stand for the target
host: app-resources  # the Rust host the tests and `make run` start (native/target/release/skyde-host)
	cd native && cargo build --release -q

native: app-resources  # the Rust host (native/): format drift, lints as errors, its tests
	cd native && cargo fmt --check && cargo clippy --all-targets -q && cargo test -q

# What the app reads at run time, staged in native/target/app-resources: the host page and each
# plugin's manifest and page half (service halves are linked into the app; tests and sources stay
# out). tauri.conf.json lists the folder as the bundle's resources and the app crate's build step
# checks it exists, so every build of the app stages it first. `--delete` keeps the copy exact.
app-resources:
	mkdir -p native/target/app-resources
	rsync -a --delete --exclude node_modules frontend/ native/target/app-resources/frontend/
	rsync -a --delete --prune-empty-dirs --include '*/' --include '/*/manifest.json' \
	  --include '/*/page/***' --exclude '*' plugins/ native/target/app-resources/plugins/

# The app icon, compiled from its Icon Composer source (layers the system restyles: default, dark,
# clear, tinted) into the asset catalog tauri.conf.json places in the bundle; needs Xcode's actool.
# icons/icon.png is the flat export of the same icon, for the window and for macOS before 26.
# Paths are absolute: actool hands them to a helper process that has its own working directory.
app-icon:
	mkdir -p native/target/app-icon
	xcrun actool $(CURDIR)/native/crates/app/icons/AppIcon.icon \
	  --compile $(CURDIR)/native/target/app-icon --app-icon AppIcon --platform macosx \
	  --target-device mac --minimum-deployment-target 11.0 \
	  --output-partial-info-plist $(CURDIR)/native/target/app-icon/partial.plist >/dev/null

app-bundle: host app-icon  # the macOS app bundle (needs `cargo install tauri-cli --version '^2'`); no Python inside
	cd native/crates/app && cargo tauri build

# Install the app as a Homebrew cask from a local tap (no network, nothing is published). The cask is
# packaging/skyde.rb.in with the version, the zipped bundle's path and its sha256 filled in.
BREW_TAP := skyde/local
BREW_BUILD := native/target/brew
BREW_ZIP := $(abspath $(BREW_BUILD))/SkyDE.zip
BREW_CASK := $(BREW_BUILD)/skyde.rb
BUNDLE := native/target/release/bundle/macos/SkyDE.app

.PHONY: brew-cask brew-install brew-uninstall
brew-cask:  # write $(BREW_CASK) from the template for the zip $(BREW_ZIP)
	mkdir -p $(BREW_BUILD)
	sed -e 's|@VERSION@|$(shell sed -n 's/^version = "\(.*\)"/\1/p' native/Cargo.toml | head -1)|' \
	  -e 's|@SHA256@|$(shell shasum -a 256 $(BREW_ZIP) | cut -d' ' -f1)|' \
	  -e 's|@ZIP@|$(BREW_ZIP)|' packaging/skyde.rb.in > $(BREW_CASK)

brew-install: app-bundle  # build the app, then install or reinstall it as the cask $(BREW_TAP)/skyde
	codesign --force --deep --sign - $(BUNDLE)  # seal the resources: the build only signs the binary
	mkdir -p $(BREW_BUILD)
	ditto -c -k --keepParent $(BUNDLE) $(BREW_ZIP)
	$(MAKE) brew-cask
	brew tap | grep -qx $(BREW_TAP) || brew tap-new --no-git $(BREW_TAP)
	mkdir -p "$$(brew --repository $(BREW_TAP))/Casks"
	cp $(BREW_CASK) "$$(brew --repository $(BREW_TAP))/Casks/skyde.rb"
	if brew list --cask skyde >/dev/null 2>&1; then brew reinstall --cask $(BREW_TAP)/skyde; \
	else brew install --cask $(BREW_TAP)/skyde; fi

brew-uninstall:
	brew uninstall --cask skyde

gate: format-check type-check native host
	$(PY) -m pytest -q -n 4 --dist loadfile --durations=15 -m 'not live' tests plugins  # host and plugin tests
	$(PY) -m pytest -q -m live tests  # real hardware counters: serial, nothing else running from this gate

screenshots: host  # regenerate docs/images/ from examples/tour.md through the test rig's browser (no app window)
	$(PY) tools/screenshots.py

run: host  # the app window on DECK (a deck or a workspace folder), the venv's Python for Sphinx template builds
	native/target/release/skyde-host --python $(abspath $(PY)) $(DECK)
