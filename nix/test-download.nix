# Runs setup/test-download in a virtual machine, because it needs namespaces of its own.
{
  lib,
  testers,
  bash,
  coreutils,
  curl,
  diffutils,
  findutils,
  gawk,
  gnugrep,
  gnused,
  iproute2,
  python3,
  unzip,
  util-linux,
}:
let
  # It hides /run from itself, where NixOS has its programs.
  tools = [
    bash
    coreutils
    curl
    diffutils
    findutils
    gawk
    gnugrep
    gnused
    iproute2
    unzip
    util-linux
  ];
in
testers.runNixOSTest {
  name = "apklander-download";
  nodes.machine.virtualisation = {
    cores = 4;
    memorySize = 4096;
  };
  testScript = ''
    # The daemon has to know the same release as the script.
    machine.succeed("grep -x \"const FIXES_NUMBER: u32 = $(sed -n 's/^fixes_number=//p' ${../setup}/apklander-setup);\" ${../crates/apklander/src/waydroid.rs}")
    print(machine.succeed("PATH=${lib.makeBinPath tools} ${lib.getExe python3} ${../setup}/test-download 2>&1"))
  '';
}
