{ lib, pkgs }:
let
  yaml = pkgs.formats.yaml { };

  grammar = name: extensions: {
    libraryPath = "${pkgs.tree-sitter-grammars."tree-sitter-${name}"}/parser";
    languageSymbol = "tree_sitter_${name}";
    expandoChar = "_";
    inherit extensions;
  };

  everywhere = [
    "^#!"
    "spellchecker:"
  ];

  notices = [
    "Copyright (\\(c\\)|©|\\d{4})"
    "SPDX-License-Identifier: "
  ];

  script = [
    "@ts-(check|expect-error)"
    "^/// <reference "
    "oxlint-disable"
    "[@#]__PURE__"
    "@vite-ignore"
  ];

  nuMain = {
    kind = "decl_def";
    has = {
      any = [
        { kind = "cmd_identifier"; }
        { kind = "val_string"; }
      ];
      regex = "^[\"']?main\\b";
    };
  };

  languages = {
    rust = {
      kinds = [
        "line_comment"
        "block_comment"
      ];
      runs = [
        "^//\\s*SAFETY:"
        "^///\\s*# Safety"
      ];
    };
    ts.allow = script;
    tsx.allow = script;
    js.allow = script ++ [ "^/\\*\\*[\\s\\S]*@(type|typedef|param|returns|template)\\b" ];
    css = { };
    html = { };
    svelte.allow = [ "svelte-ignore" ];
    swift.kinds = [
      "comment"
      "multiline_comment"
    ];
    wgsl.kinds = [
      "line_comment"
      "block_comment"
    ];
    nix = { };
    bash = { };
    python = { };
    ruby = { };
    toml = { };
    yaml.allow = [
      "^# v\\d+(\\.\\d+)*$"
      "^# zizmor: ignore"
    ];
    nu.rules = [
      { precedes = nuMain; }
      { precedes.matches = "allowed"; }
      {
        inside = {
          kind = "parameter_bracks";
          inside = nuMain;
          stopBy = "end";
        };
      }
    ];
    just.rules = [ { precedes.kind = "recipe"; } ];
  };

  rule =
    language:
    {
      kinds ? [ "comment" ],
      allow ? [ ],
      runs ? [ ],
      rules ? [ ],
    }:
    let
      comment.any = map (kind: { inherit kind; }) kinds;
      matching = patterns: { regex = lib.concatStringsSep "|" patterns; };
      commentThat = rule: {
        all = [
          comment
          rule
        ];
      };
    in
    yaml.generate "no-comments-${language}.yml" {
      id = "no-comments-${language}";
      inherit language;
      severity = "error";
      message = "Comments are not allowed. Say it in the code, or in the commit message.";
      utils = {
        notice-above = commentThat {
          any = [
            (matching notices)
            { follows.matches = "notice-above"; }
          ];
        };
        notice-below = commentThat {
          any = [
            (matching notices)
            { precedes.matches = "notice-below"; }
          ];
        };
        allowed = commentThat {
          any = [
            { matches = "notice-above"; }
            { matches = "notice-below"; }
            (matching (everywhere ++ allow ++ runs))
          ]
          ++ rules;
        };
      }
      // lib.optionalAttrs (runs != [ ]) {
        run = commentThat {
          any = [
            (matching runs)
            { follows.matches = "run"; }
          ];
        };
      };
      rule = comment // {
        not.any = [
          { matches = "allowed"; }
        ]
        ++ lib.optional (runs != [ ]) { matches = "run"; };
      };
    };
in
yaml.generate "sgconfig.yml" {
  ruleDirs = [
    "${pkgs.runCommand "no-comments" { } ''
      mkdir $out
      cp ${toString (lib.mapAttrsToList rule languages)} $out
    ''}"
  ];
  customLanguages = {
    nu = grammar "nu" [ "nu" ];
    svelte = grammar "svelte" [ "svelte" ];
    just = grammar "just" [ "justfile" ];
    wgsl = grammar "wgsl" [ "wgsl" ];
    toml = grammar "toml" [ "toml" ];
  };
  languageGlobs.just = [ "justfile" ];
  languageInjections = [
    {
      hostLanguage = "svelte";
      rule = {
        kind = "raw_text";
        pattern = "_CONTENT";
        inside.kind = "script_element";
      };
      injected = "ts";
    }
    {
      hostLanguage = "svelte";
      rule = {
        kind = "raw_text";
        pattern = "_CONTENT";
        inside.kind = "style_element";
      };
      injected = "css";
    }
    {
      hostLanguage = "svelte";
      rule = {
        kind = "raw_text_expr";
        pattern = "_CONTENT";
      };
      injected = "ts";
    }
  ];
}
