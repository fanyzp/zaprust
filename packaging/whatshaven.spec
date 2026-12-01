Name:           whatshaven
Version:        @VERSION@
Release:        1
Summary:        WhatsHaven, a fast native WhatsApp client
License:        MIT
BuildArch:      @ARCH@
URL:            https://github.com/t3z4/whatshaven

%description
A native WhatsApp desktop client written in Rust. Every
feature is built into the app itself: chats, calls, media,
communities, and channels, with no web content rendered.

%install
mkdir -p %{buildroot}/usr/bin
mkdir -p %{buildroot}/usr/share/applications
mkdir -p %{buildroot}/usr/share/icons/hicolor/512x512/apps
cp @STAGE@/usr/bin/whatshaven %{buildroot}/usr/bin/whatshaven
cp @STAGE@/usr/share/applications/whatshaven.desktop %{buildroot}/usr/share/applications/whatshaven.desktop
cp @STAGE@/usr/share/icons/hicolor/512x512/apps/whatshaven.png %{buildroot}/usr/share/icons/hicolor/512x512/apps/whatshaven.png

%files
/usr/bin/whatshaven
/usr/share/applications/whatshaven.desktop
/usr/share/icons/hicolor/512x512/apps/whatshaven.png
