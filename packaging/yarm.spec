Name:           yarm
Version:        %{upstream_version}
Release:        1%{?dist}
Summary:        Native multi-account Matrix client for GNOME
License:        MIT
URL:            https://github.com/sbuschjaeger/yarm
Source0:        yarm-%{version}.tar.gz
BuildRequires:  gcc-c++, make, cmake, perl, pkgconf-pkg-config
BuildRequires:  pkgconfig(gtk4) >= 4.12, pkgconfig(libadwaita-1) >= 1.4
BuildRequires:  pkgconfig(sqlite3), pkgconfig(gtksourceview-5), pkgconfig(libspelling-1), glib2-devel
Requires:       /usr/bin/gapplication
Recommends:     libsecret, gnome-keyring
Suggests:       python3-gobject, gtk3, libayatana-appindicator-gtk3

%description
YARM combines encrypted conversations from several Matrix accounts in
one GTK window with room groups, threads and local history search.

%prep
%autosetup

%build
make build

%install
make install-files PREFIX=%{_prefix} DESTDIR=%{buildroot}

%files
%doc README.md
%license %{_datadir}/licenses/org.example.MatrixNativeDev/LICENSE
%{_bindir}/matrix-native-dev
%{_datadir}/applications/org.example.MatrixNativeDev.desktop
%{_datadir}/dbus-1/services/org.example.MatrixNativeDev.service
%{_datadir}/metainfo/org.example.MatrixNativeDev.metainfo.xml
%{_datadir}/icons/hicolor/*/apps/org.example.MatrixNativeDev.*

%changelog
* Tue Dec 08 2026 Sebastian Buschjäger <sbuschjaeger@users.noreply.github.com> - 0.1.1-1
- Update live history, reactions, notifications, sidebar grouping and session renewal.

* Sat Dec 05 2026 Sebastian Buschjäger <sbuschjaeger@users.noreply.github.com> - 0.1.0-1
- Initial Fedora package.
