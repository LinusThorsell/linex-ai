let
  nixpkgsRevision = "9387b3fcc0c23c86661636da63faabad4235a0a6";
  nixpkgsSha256 = "0364mbq5s3yjj1bq5qhwwsllxmgsrjfydh6377wky4y0zap89apd";
  pkgs = import (builtins.fetchTarball {
    url = "https://github.com/NixOS/nixpkgs/archive/${nixpkgsRevision}.tar.gz";
    sha256 = nixpkgsSha256;
  }) { };

  nodeVersion = "24.20.0";
  nodeArchive =
    {
      "x86_64-linux" = {
        platform = "linux-x64";
        sha256 = "2f2c0da162318f0de47665410c7c8c2ed3d36c8f3105de4bbc61176c70a7cbf2";
      };
      "aarch64-linux" = {
        platform = "linux-arm64";
        sha256 = "5f4ddab610c1ab2016b3c227cebdbf6d9495161487e4739c7b90090595f465f7";
      };
      "x86_64-darwin" = {
        platform = "darwin-x64";
        sha256 = "26fc30891004603d094eed11de5efcd03bbd2efbc35c177fc72648d5d7a7701b";
      };
      "aarch64-darwin" = {
        platform = "darwin-arm64";
        sha256 = "b7bf7707070b950ba1ec5f1af3bb6de0f2b1962c5033973d94068ab021ef3014";
      };
    }
    .${pkgs.stdenv.hostPlatform.system} or (throw "unsupported development platform");

  nodejsPinned = pkgs.stdenvNoCC.mkDerivation {
    pname = "nodejs";
    version = nodeVersion;
    src = pkgs.fetchurl {
      url = "https://nodejs.org/dist/v${nodeVersion}/node-v${nodeVersion}-${nodeArchive.platform}.tar.xz";
      sha256 = nodeArchive.sha256;
    };
    nativeBuildInputs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.autoPatchelfHook ];
    buildInputs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.stdenv.cc.cc.lib ];
    dontBuild = true;
    installPhase = ''
      runHook preInstall
      mkdir -p "$out"
      cp -R ./* "$out/"
      runHook postInstall
    '';
  };
in
pkgs.mkShell {
  packages = [
    pkgs.actionlint
    pkgs.bash
    nodejsPinned
    pkgs.cacert
    pkgs.chromium
    pkgs.coreutils
    pkgs.docker-client
    pkgs.docker-compose
    pkgs.git
    pkgs.gnumake
    pkgs.nixfmt
    pkgs.openssl
    pkgs.rustup
  ];

  shellHook = ''
    export COREPACK_HOME="$PWD/.cache/corepack"
    export PNPM_HOME="$PWD/.cache/pnpm"
    export PATH="$PNPM_HOME:$PATH"
    export PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH="${pkgs.chromium}/bin/chromium"
  '';
}
