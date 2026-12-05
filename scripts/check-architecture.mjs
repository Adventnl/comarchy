import { readdirSync, readFileSync } from 'node:fs';
import { join, normalize, relative, resolve, sep } from 'node:path';
import ts from 'typescript';

const source = resolve('src');
const boundaries = {
  pages: ['pages', 'components', 'hooks', 'shared', 'router'],
  components: ['components', 'hooks', 'shared'],
  hooks: ['hooks', 'services', 'connectors', 'shared'],
  services: ['services', 'connectors', 'shared'],
  connectors: ['connectors', 'shared'],
  shared: ['shared'],
  router: ['shared'],
};
const violations = [];

function checkDirectory(directory) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const file = join(directory, entry.name);
    if (entry.isDirectory()) {
      checkDirectory(file);
    } else if (/\.tsx?$/.test(entry.name)) {
      checkFile(file);
    }
  }
}

function checkFile(file) {
  const path = relative(source, file);
  const layer = path.split(sep)[0];
  const allowed = boundaries[layer];
  if (!allowed && path !== 'main.tsx') {
    violations.push(`${path} is outside a frontend layer`);
  }
  const tree = ts.createSourceFile(file, readFileSync(file, 'utf8'), ts.ScriptTarget.Latest, true);
  function visit(node) {
    let specifier;
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) specifier = node.moduleSpecifier;
    if (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword) specifier = node.arguments[0];
    if (specifier && ts.isStringLiteral(specifier)) {
      const target = specifier.text;
      if (ts.isExportDeclaration(node)) violations.push(`${path} re-exports from ${target}`);
      if (target.startsWith('@tauri-apps/') && layer !== 'connectors') {
        violations.push(`${path} accesses Tauri outside a connector`);
      }
      if (target.startsWith('.') && allowed) {
        const dependency = relative(source, normalize(join(file, '..', target))).split(sep)[0];
        if (!allowed.includes(dependency)) violations.push(`${path} depends on ${target}`);
      }
    }
    ts.forEachChild(node, visit);
  }
  visit(tree);
}

checkDirectory(source);
if (violations.length) {
  for (const violation of violations) console.error(violation);
  process.exitCode = 1;
}
