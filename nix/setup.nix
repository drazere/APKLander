# Puts the bridge into Waydroid. Runs as root.
{
  lib,
  stdenvNoCC,
  makeWrapper,
  coreutils,
  curl,
  diffutils,
  gawk,
  gnugrep,
  gnused,
  unzip,
  bash,
  bridge,
}:
stdenvNoCC.mkDerivation {
  pname = "apklander-setup";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../setup/apklander-setup
      ../data
    ];
  };

  nativeBuildInputs = [ makeWrapper ];
  buildInputs = [ bash ];
  dontBuild = true;
  installPhase = ''
    runHook preInstall
    install -Dm755 -t $out/bin setup/apklander-setup
    install -Dm644 -t $out/lib/systemd/system data/apklander-cores@.service data/apklander-hibernate.service
    install -Dm644 -t $out/share/polkit-1/rules.d data/io.github.drazere.APKLander.rules
    substituteInPlace $out/bin/apklander-setup --subst-var-by bridge ${bridge}
    substituteInPlace $out/lib/systemd/system/* --subst-var-by bindir $out/bin
    wrapProgram $out/bin/apklander-setup --prefix PATH : ${
      lib.makeBinPath [
        coreutils
        curl
        diffutils
        gawk
        gnugrep
        gnused
        unzip
      ]
    }
    runHook postInstall
  '';

  meta = {
    description = "Puts APKLander's part for Android into Waydroid";
    license = lib.licenses.gpl3Plus;
    platforms = [ "x86_64-linux" ];
    mainProgram = "apklander-setup";
  };
}
