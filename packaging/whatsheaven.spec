Name:           whatsheaven
Version:        @VERSION@
Release:        1
Obsoletes:      whatshaven < @VERSION@
Summary:        WhatsHeaven, a fast native WhatsApp client
License:        MIT
BuildArch:      @ARCH@
URL:            https://github.com/t3z4/whatsheaven

%description
A native WhatsApp desktop client written in Rust. Every
feature is built into the app itself: chats, calls, media,
communities, and channels, with no web content rendered.

%install
mkdir -p %{buildroot}/usr/bin
mkdir -p %{buildroot}/usr/share/applications
mkdir -p %{buildroot}/usr/share/icons/hicolor/512x512/apps
mkdir -p %{buildroot}/usr/share/licenses/whatsheaven/dicts
cp @STAGE@/usr/bin/whatsheaven %{buildroot}/usr/bin/whatsheaven
cp @STAGE@/usr/share/applications/whatsheaven.desktop %{buildroot}/usr/share/applications/whatsheaven.desktop
cp @STAGE@/usr/share/icons/hicolor/512x512/apps/whatsheaven.png %{buildroot}/usr/share/icons/hicolor/512x512/apps/whatsheaven.png
cp @STAGE@/usr/share/licenses/whatsheaven/dicts/NOTICE.md %{buildroot}/usr/share/licenses/whatsheaven/dicts/NOTICE.md
cp @STAGE@/usr/share/licenses/whatsheaven/dicts/README-en_US.txt %{buildroot}/usr/share/licenses/whatsheaven/dicts/README-en_US.txt
cp @STAGE@/usr/share/licenses/whatsheaven/dicts/LICENSE-id_ID %{buildroot}/usr/share/licenses/whatsheaven/dicts/LICENSE-id_ID

%files
/usr/bin/whatsheaven
/usr/share/applications/whatsheaven.desktop
/usr/share/icons/hicolor/512x512/apps/whatsheaven.png
/usr/share/licenses/whatsheaven/dicts/NOTICE.md
/usr/share/licenses/whatsheaven/dicts/README-en_US.txt
/usr/share/licenses/whatsheaven/dicts/LICENSE-id_ID
