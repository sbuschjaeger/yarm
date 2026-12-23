PREFIX ?= /usr/local
APP_ID = org.example.MatrixNativeDev

.PHONY: build test verify verify-offline verify-ui verify-full install install-user install-files
build:
	cargo build --release --locked --target-dir target

test:
	cargo fmt --check
	cargo check --locked --all-targets
	cargo clippy --locked --all-targets -- -D warnings
	INSTA_UPDATE=no cargo nextest run --locked --all-features

verify:
	just verify

verify-offline:
	just verify-offline

verify-ui:
	scripts/verify-ui.sh

verify-full:
	just verify-full

install-user:
	$(MAKE) install PREFIX="$(HOME)/.local"

install: build
	$(MAKE) install-files

install-files:
	install -Dm644 LICENSE "$(DESTDIR)$(PREFIX)/share/licenses/$(APP_ID)/LICENSE"
	install -Dm755 target/release/yarm "$(DESTDIR)$(PREFIX)/bin/yarm"
	install -d "$(DESTDIR)$(PREFIX)/share/applications"
	sed -e 's|^Icon=$(APP_ID)$$|Icon=$(if $(filter /app /usr,$(PREFIX)),$(APP_ID),$(PREFIX)/share/icons/hicolor/256x256/apps/$(APP_ID).png)|' -e 's|^Exec=yarm$$|Exec="$(PREFIX)/bin/yarm"|' data/$(APP_ID).desktop > "$(DESTDIR)$(PREFIX)/share/applications/$(APP_ID).desktop"
	install -Dm644 data/$(APP_ID).png "$(DESTDIR)$(PREFIX)/share/icons/hicolor/256x256/apps/$(APP_ID).png"
	install -Dm644 icon.svg "$(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/$(APP_ID).svg"
	install -Dm644 data/$(APP_ID).metainfo.xml "$(DESTDIR)$(PREFIX)/share/metainfo/$(APP_ID).metainfo.xml"
	install -d "$(DESTDIR)$(PREFIX)/share/dbus-1/services"
	sed 's|/usr/bin/env yarm|"$(PREFIX)/bin/yarm"|' data/$(APP_ID).service > "$(DESTDIR)$(PREFIX)/share/dbus-1/services/$(APP_ID).service"
