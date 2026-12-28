# The daemon and the command line.
{
  lib,
  rustPlatform,
  setup,
  panel,
  bridge,
}:
rustPlatform.buildRustPackage {
  pname = "apklander";
  version = "0.1.0";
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

  postInstall = ''
    install -Dm644 -t $out/lib/systemd/user data/apklander.service
    install -Dm644 -t $out/share/dbus-1/services data/io.github.drazere.APKLander.service
    substituteInPlace $out/lib/systemd/user/* $out/share/dbus-1/services/* --subst-var-by bindir $out/bin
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
