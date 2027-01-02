# The daemon and the command line.
{
  lib,
  rustPlatform,
  libx11,
  setup,
  panel,
  bridge,
}:
rustPlatform.buildRustPackage {
  pname = "apklander";
  version = "0.1.6";
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates
      ../data
    ];
  };
  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [ "--package=apklander" ];
  cargoTestFlags = [ "--package=apklander" ];

  # The rules for accents and the Compose key.
  env.APKLANDER_XLOCALEDIR = "${libx11}/share/X11/locale";

  postInstall = ''
    install -Dm644 -t $out/lib/systemd/user data/apklander.service
    # The other services for the whole computer are in the package `setup`. This one runs the program from here.
    install -Dm644 -t $out/lib/systemd/system data/apklander-shrink@.service
    install -Dm644 -t $out/share/dbus-1/services data/io.github.drazere.APKLander.service
    substituteInPlace $out/lib/systemd/{system,user}/* $out/share/dbus-1/services/* --subst-var-by bindir $out/bin
  '';

  # The other parts, which the NixOS module uses from here.
  passthru = { inherit setup panel bridge; };

  meta = {
    description = "Android apps as normal Linux windows";
    homepage = "https://github.com/drazere/APKLander";
    license = lib.licenses.gpl3Plus;
    platforms = [ "x86_64-linux" ];
    mainProgram = "apklander";
  };
}
