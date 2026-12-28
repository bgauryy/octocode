// Resolve identifier calls between module-level functions using the TS compiler.
import ts from 'typescript';
import { readdirSync } from 'node:fs';
import { join, relative } from 'node:path';

const root = process.argv[2];
const dir = join(root, 'packages/math/src');
const files = readdirSync(dir, { recursive: true })
  .filter(file => file.endsWith('.ts'))
  .map(file => join(dir, file));
const program = ts.createProgram(files, {
  types: [],
  module: ts.ModuleKind.ESNext,
  moduleResolution: ts.ModuleResolutionKind.Bundler,
});
const checker = program.getTypeChecker();
const definitions = new Map();
const line = node =>
  node.getSourceFile().getLineAndCharacterOfPosition(node.getStart()).line + 1;

function register(node, body) {
  if (!body || !node.name || !ts.isIdentifier(node.name)) return;
  definitions.set(node, {
    body,
    id: [
      relative(root, node.getSourceFile().fileName),
      line(node.name),
      node.name.text,
    ],
  });
}

for (const file of files) {
  for (const stmt of program.getSourceFile(file).statements) {
    if (ts.isFunctionDeclaration(stmt)) register(stmt, stmt.body);
    if (
      !ts.isVariableStatement(stmt) ||
      !(stmt.declarationList.flags & ts.NodeFlags.Const)
    )
      continue;
    for (const decl of stmt.declarationList.declarations) {
      const fn = decl.initializer;
      if (fn && (ts.isArrowFunction(fn) || ts.isFunctionExpression(fn)))
        register(decl, fn.body);
    }
  }
}

const calls = [];
for (const { body, id } of definitions.values()) {
  function visit(node) {
    if (ts.isFunctionLike(node) || ts.isClassLike(node)) return;
    if (ts.isCallExpression(node) && ts.isIdentifier(node.expression)) {
      let symbol = checker.getSymbolAtLocation(node.expression);
      if (symbol && symbol.flags & ts.SymbolFlags.Alias)
        symbol = checker.getAliasedSymbol(symbol);
      const target = definitions.get(symbol?.valueDeclaration);
      if (target) calls.push([id, target.id, line(node.expression)]);
    }
    ts.forEachChild(node, visit);
  }
  visit(body);
}
console.log(JSON.stringify(calls));
