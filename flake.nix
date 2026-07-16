{
  description = "Jotter — a native GTK4/libadwaita client for Memos";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    crane.url = "github:ipetkov/crane";
  };

  outputs =
    {
      self,
      nixpkgs,
      flake-utils,
      fenix,
      crane,
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = import nixpkgs { inherit system; };

        # Pinned stable Rust toolchain via fenix (reproducible, works on aarch64 too).
        rustToolchain = fenix.packages.${system}.stable.toolchain;

        craneLib = (crane.mkLib pkgs).overrideToolchain rustToolchain;

        # Native build inputs needed at compile time.
        nativeBuildInputs = with pkgs; [
          pkg-config
          wrapGAppsHook4
          glib # provides glib-compile-schemas / glib-compile-resources
          desktop-file-utils
          appstream # validate metainfo
        ];

        # Libraries the app links against.
        buildInputs = with pkgs; [
          glib
          gtk4
          libadwaita
          # gtk4-rs -sys crates link these directly, so they must be present at
          # link time AND on the runtime library path (see shellHook).
          pango
          cairo
          gdk-pixbuf
          graphene
          harfbuzz
          # reqwest uses rustls, so no OpenSSL is needed. The Secret Service
          # backend is provided at runtime by the DE; oo7 talks to it over D-Bus.
        ];

        # Cleaned source (Rust/TOML only) for the dependency layer — keeps the
        # crane cache warm across data/README/etc. edits.
        cleanSrc = craneLib.cleanCargoSource ./.;

        # Full source for the final build so postInstall can reach data/*.
        fullSrc = pkgs.lib.fileset.toSource {
          root = ./.;
          fileset = pkgs.lib.fileset.unions [
            (craneLib.fileset.commonCargoSources ./.)
            ./data
          ];
        };

        commonArgs = {
          inherit nativeBuildInputs buildInputs;
          strictDeps = true;
        };

        # Dependencies compiled against the cleaned source.
        cargoArtifacts = craneLib.buildDepsOnly (commonArgs // { src = cleanSrc; });

        jotter = craneLib.buildPackage (
          commonArgs
          // {
            src = fullSrc;
            inherit cargoArtifacts;

            # Install the desktop file, icon, metainfo and gschema, then compile
            # the schema so the installed app launches without GSETTINGS_SCHEMA_DIR.
            postInstall = ''
              install -Dm644 data/io.matv.Jotter.desktop \
                $out/share/applications/io.matv.Jotter.desktop
              install -Dm644 data/io.matv.Jotter.metainfo.xml \
                $out/share/metainfo/io.matv.Jotter.metainfo.xml
              install -Dm644 data/icons/hicolor/scalable/apps/io.matv.Jotter.svg \
                $out/share/icons/hicolor/scalable/apps/io.matv.Jotter.svg
              install -Dm644 data/io.matv.Jotter.gschema.xml \
                $out/share/glib-2.0/schemas/io.matv.Jotter.gschema.xml
              glib-compile-schemas $out/share/glib-2.0/schemas
            '';

            # crane doesn't stamp the GUI libraries into the binary's RPATH, so the
            # wrapped app can't find libadwaita/gtk4/glib at runtime (ldd shows them
            # "not found"). Put them on the wrapper's LD_LIBRARY_PATH.
            preFixup = ''
              gappsWrapperArgs+=(
                --prefix LD_LIBRARY_PATH : "${pkgs.lib.makeLibraryPath buildInputs}"
              )
            '';

            meta = with pkgs.lib; {
              description = "Native GTK4/libadwaita client for Memos notes";
              homepage = "https://github.com/syntheit/jotter";
              license = licenses.gpl3Plus;
              mainProgram = "jotter";
              platforms = platforms.linux;
            };
          }
        );
      in
      {
        packages = {
          default = jotter;
          jotter = jotter;
        };

        apps.default = flake-utils.lib.mkApp {
          drv = jotter;
          name = "jotter";
        };

        devShells.default = pkgs.mkShell {
          inherit buildInputs;
          nativeBuildInputs = nativeBuildInputs ++ [
            rustToolchain
            fenix.packages.${system}.stable.rust-analyzer
            pkgs.clippy
          ];

          # Point gio::Settings at the locally compiled schema during dev.
          shellHook = ''
            export GSETTINGS_SCHEMA_DIR="$PWD/data"
            export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath buildInputs}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
            if [ -f data/io.matv.Jotter.gschema.xml ]; then
              glib-compile-schemas data 2>/dev/null || true
            fi
            echo "jotter devshell — run: cargo run"
          '';
        };
      }
    );
}
