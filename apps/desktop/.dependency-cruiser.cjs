/** Module boundaries of the interface (spec section 9: feature folders import only from shared/). */
module.exports = {
  forbidden: [
    {
      name: "feature-imports-only-shared-and-bindings",
      comment:
        "A feature folder imports only from src/shared/, src/bindings/ and itself. Move what two features need into src/shared/.",
      severity: "error",
      from: { path: "^src/features/([^/]+)/", pathNot: "\\.test\\.tsx?$" },
      to: { path: "^src/", pathNot: ["^src/features/$1/", "^src/shared/", "^src/bindings/"] },
    },
    {
      name: "shared-imports-no-feature-or-app",
      comment: "src/shared/ is used by the features, so it cannot depend on them or on the app shell.",
      severity: "error",
      from: { path: "^src/shared/", pathNot: "\\.test\\.tsx?$" },
      to: { path: "^src/(features|app)/" },
    },
    {
      name: "bindings-stand-alone",
      comment: "src/bindings/ is generated from the Rust commands and depends on nothing else in the interface.",
      severity: "error",
      from: { path: "^src/bindings/", pathNot: "\\.test\\.tsx?$" },
      to: { path: "^src/(features|shared|app|test)/" },
    },
    {
      name: "no-test-code-in-the-app",
      severity: "error",
      from: { path: "^src/", pathNot: ["\\.test\\.tsx?$", "^src/test/"] },
      to: { path: ["^src/test/", "\\.test\\.tsx?$"] },
    },
    { name: "no-circular", severity: "error", from: {}, to: { circular: true } },
    { name: "not-to-unresolvable", severity: "error", from: {}, to: { couldNotResolve: true, pathNot: "\\?raw$" } },
  ],
  options: {
    doNotFollow: { path: "node_modules" },
    tsPreCompilationDeps: true,
    tsConfig: { fileName: "tsconfig.json" },
    enhancedResolveOptions: {
      exportsFields: ["exports"],
      conditionNames: ["import", "require", "node", "default", "types"],
      extensions: [".ts", ".tsx", ".js", ".json"],
    },
  },
};
