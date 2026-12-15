{ pkgs, inputs, ... }:

{
  # Rust toolchain spec is rust-toolchain.toml (official rustup format).
  # rustup reads it on a bare machine; devenv reads the same file through
  # rust-overlay (fromRustupToolchainFile) inside this shell.
  languages.rust = {
    enable = true;
    toolchainFile = ./rust-toolchain.toml;
    lsp.enable = false;
  };

  # Build-support tools only; general CLI tools come from the machine-wide
  # nix profile (see gstack-toolchain), cargo subcommands from cargo-install.
  packages = [
    pkgs.git
    pkgs.sccache
  ];

  cachix.pull = [ "devenv" ];
  dotenv.enable = false;
}
