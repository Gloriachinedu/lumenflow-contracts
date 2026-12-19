import html from "@html-eslint/eslint-plugin";
import jsdoc from "eslint-plugin-jsdoc";
import globals from "globals";

export default [
  // Plain .js files (browser environment)
  {
    files: ["frontend/**/*.js", "dashboard/**/*.js"],
    languageOptions: {
      globals: { ...globals.browser },
    },
    rules: {
      "no-unused-vars": ["warn", { argsIgnorePattern: "^_|^e$" }],
      eqeqeq: ["warn", "smart"],
    },
  },
  // Inline <script> blocks inside HTML files
  {
    ...html.configs["flat/recommended"],
    files: ["frontend/**/*.html", "dashboard/**/*.html"],
    languageOptions: {
      parser: html.parser,
      globals: { ...globals.browser },
    },
    rules: {
      ...html.configs["flat/recommended"].rules,
      "no-unused-vars": ["warn", { argsIgnorePattern: "^_|^e$" }],
      eqeqeq: ["warn", "smart"],
    },
  },
  // TypeScript SDK sources: enforce JSDoc on exported types/interfaces/enums
  {
    files: ["sdk/src/**/*.ts"],
    plugins: { jsdoc },
    settings: {
      jsdoc: {
        mode: "typescript",
        tagNamePreference: {
          description: "description",
          property: "property",
        },
      },
    },
    rules: {
      "jsdoc/require-jsdoc": [
        "error",
        {
          publicOnly: true,
          require: {
            FunctionDeclaration: false,
            MethodDefinition: false,
            ClassDeclaration: false,
            ArrowFunctionExpression: false,
            FunctionExpression: false,
          },
          contexts: [
            "TSInterfaceDeclaration",
            "TSTypeAliasDeclaration",
            "TSEnumDeclaration",
            "TSEnumMember",
            "ExportNamedDeclaration",
          ],
          checkConstructors: false,
          checkGetters: false,
          checkSetters: false,
          enableFixer: false,
        },
      ],
      "jsdoc/require-description": [
        "error",
        {
          contexts: [
            "TSInterfaceDeclaration",
            "TSTypeAliasDeclaration",
            "TSEnumDeclaration",
          ],
          descriptionStyle: "body",
        },
      ],
      "jsdoc/require-property": [
        "error",
        {
          contexts: ["TSInterfaceDeclaration", "TSTypeAliasDeclaration"],
        },
      ],
      "jsdoc/require-property-description": [
        "error",
        {
          contexts: ["TSInterfaceDeclaration", "TSTypeAliasDeclaration"],
        },
      ],
      "jsdoc/require-param-description": "error",
      "jsdoc/require-returns-description": "error",
      "jsdoc/check-tag-names": "error",
      "jsdoc/check-param-names": "error",
      "jsdoc/check-property-names": "error",
      "jsdoc/empty-tags": "error",
      "jsdoc/no-undefined-types": "off",
      "jsdoc/valid-types": "error",
    },
  },
];