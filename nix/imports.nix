# Copies a config and everything that it imports to the Nix store, without the other
# files around them. Returns the path of the copy.
{ lib }:
config:

let
  # Finds the paths in imports. They cannot be calculated, so this does not need to
  # understand the config. It may also find some in comments, which does no harm.
  imports =
    file:
    let
      import = "import[[:space:]]*\\([[:space:]]*\"(\\.\\.?/[^\"\\\\]+)\"";
      found = lib.filter lib.isList (builtins.split import (builtins.readFile file));
    in
    map (match: dirOf file + "/${lib.head match}") found;

  # The compiler reports the files that are missing.
  isFile = file: builtins.pathExists file && builtins.readFileType file != "directory";
  item = file: {
    key = toString file;
    inherit file;
  };
  files = map (found: found.file) (
    builtins.genericClosure {
      startSet = [ (item config) ];
      operator = found: map item (lib.filter isFile (imports found.file));
    }
  );

  contains = folder: lib.all (file: lib.hasPrefix "${toString folder}/" (toString file)) files;
  # The closest folder that contains all of them.
  closest =
    folder: if contains folder || folder == dirOf folder then folder else closest (dirOf folder);
  root = closest (dirOf config);
  copy = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions files;
  };
in
# Anything other than a path is in the store already, with the files around it.
if !builtins.isPath config || lib.length files == 1 then
  "${config}"
else
  "${copy}/${lib.removePrefix "./" (lib.path.removePrefix root config)}"
