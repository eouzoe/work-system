{ pkgs, inputs, ... }:

let
  unstable = import inputs.nixpkgs-unstable { system = pkgs.stdenv.system; };
in
{
  # Rust toolchain spec is rust-toolchain.toml (official rustup format).
  # rustup reads it on a bare machine; devenv reads the same file through
  # rust-overlay (fromRustupToolchainFile) inside this shell.
  languages.rust = {
    enable = true;
    toolchainFile = ./rust-toolchain.toml;
    lsp.enable = false;
  };

  # Non-Rust tools come from Nix. Cargo subcommands with official
  # cargo-install channels stay out of Nix on purpose (see the version
  # registry in cp-lab research report 83).
  packages = [
    unstable.openjdk21
    unstable.valgrind
    unstable.git
    unstable.cargo-audit
    unstable.cargo-deny
    unstable.cargo-llvm-cov
    unstable.sccache
  ];

  cachix.pull = [ "devenv" ];
  dotenv.enable = false;
}
