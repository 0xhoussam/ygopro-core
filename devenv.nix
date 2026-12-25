{
  pkgs,
  lib,
  config,
  inputs,
  ...
}:

{
  # https://devenv.sh/basics/
  env.GREET = "devenv";

  # https://devenv.sh/packages/
  packages = [
    pkgs.git
    pkgs.emscripten
    # `cargo clippy` / `cargo fmt` / `cargo miri`: nixpkgs ships none of these
    # against the profile's rustc, so the devenv shell uses fenix's nightly
    # toolchain (cargo, rustc, clippy, rustfmt and miri all from one build).
    # Combined with the prebuilt std of wasm32-unknown-unknown: the freestanding
    # build (scripts/build-wasm-freestanding.sh) compiles for that target
    # without -Zbuild-std, and a bare fenix toolchain carries std for the host
    # only. Note: inside `devenv shell` this toolchain shadows the profile's
    # cargo, so builds made here recompile under a different rustc.
    (inputs.fenix.packages.${pkgs.system}.combine [
      inputs.fenix.packages.${pkgs.system}.latest.toolchain
      inputs.fenix.packages.${pkgs.system}.targets.wasm32-unknown-unknown.latest.rust-std
    ])
    pkgs.cargo-fuzz # the fuzz driver: fenix ships no cargo subcommand
    pkgs.valgrind # memory checking the C Lua FFI and the oracle harness
  ];

  # emscripten needs a writable cache dir
  env.EM_CACHE = "${config.devenv.state}/emscripten-cache";

  # https://devenv.sh/languages/
  # languages.rust.enable = true;

  # https://devenv.sh/processes/
  # processes.dev.exec = "${lib.getExe pkgs.watchexec} -n -- ls -la";

  # https://devenv.sh/services/
  # services.postgres.enable = true;

  # https://devenv.sh/scripts/
  scripts.hello.exec = ''
    echo hello from $GREET
  '';

  # https://devenv.sh/basics/
  enterShell = ''
    hello         # Run scripts directly
    git --version # Use packages
  '';

  # https://devenv.sh/tasks/
  # tasks = {
  #   "myproj:setup".exec = "mytool build";
  #   "devenv:enterShell".after = [ "myproj:setup" ];
  # };

  # https://devenv.sh/tests/
  enterTest = ''
    echo "Running tests"
    git --version | grep --color=auto "${pkgs.git.version}"
  '';

  # https://devenv.sh/git-hooks/
  # git-hooks.hooks.shellcheck.enable = true;

  # See full reference at https://devenv.sh/reference/options/
}
