let
  pkgs = import <nixpkgs> { };
  libPath =
    with pkgs;
    lib.makeLibraryPath [
      wayland-protocols
      wayland
      libxkbcommon
      libGL
    ];
in
pkgs.mkShell {
  packages = with pkgs; [
    cargo
    rustc
    rustfmt
    clippy

    wayland
    sqlite
    ffmpeg
  ];

  RUST_SRC_PATH = "${pkgs.rust.packages.stable.rustPlatform.rustLibSrc}";
  LD_LIBRARY_PATH = "${libPath}";
}
