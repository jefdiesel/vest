{
  description = "Vesting mini-app for Basecamp: the view of the vesting core module (LEZ vesting, RFP-017)";

  nixConfig = {
    extra-substituters = [ "https://cache.nix.logos.co/public" ];
    extra-trusted-public-keys = [ "public:l4HrXgL4nw246+LBh2SOJyhz64BoGegOYLheT/iIAPU=" ];
  };

  inputs = {
    # The builder revision Basecamp 0.3.x locks.
    logos-module-builder.url = "github:logos-co/logos-module-builder/de169fd45d7bdf6e28ce1f151b4c34880523ace9";
    # The core module this view calls. The input name must match the dependency in metadata.json.
    # Builds directly from a git checkout (including as a catalog submodule). When building from
    # a copy that is not a git checkout (e.g. stage.sh), pass
    # `--override-input vesting path:/abs/path/to/module`.
    vesting.url = "path:./module";
    vesting.inputs.logos-module-builder.follows = "logos-module-builder";
  };

  outputs = inputs@{ logos-module-builder, ... }:
    let
      inherit (logos-module-builder.inputs.nixpkgs) lib;
      root = toString ./.;
      # Exclude the nested core module, local test helpers and README (matching module/stage.sh)
      # so changes to the Rust module do not pollute the QML package or invalidate its source.
      appSrc = builtins.path {
        name = "vesting_ui-src";
        path = ./.;
        filter = path: _type:
          let rel = lib.removePrefix "${root}/" (toString path); in
          !(rel == "module" || lib.hasPrefix "module/" rel
            || rel == "tools" || lib.hasPrefix "tools/" rel
            || rel == "README.md"
            || lib.hasSuffix ".test.mjs" rel);
      };
    in
    logos-module-builder.lib.mkLogosQmlModule {
      src = appSrc;
      configFile = ./metadata.json;
      flakeInputs = inputs;
    };
}
