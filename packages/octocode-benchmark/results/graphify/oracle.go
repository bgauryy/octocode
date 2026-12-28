// Resolve unqualified calls to unique package functions. Only local source is
// available, so use go/types' successful bindings even on incomplete packages.
package main

import (
	"encoding/json"
	"go/ast"
	"go/parser"
	"go/token"
	"go/types"
	"os"
	"path/filepath"
)

func main() {
	root := os.Args[1]
	files := token.NewFileSet()
	groups := map[string][]*ast.File{}
	err := filepath.WalkDir(filepath.Join(root, "model"), func(path string, d os.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if !d.IsDir() && filepath.Ext(path) == ".go" {
			f, err := parser.ParseFile(files, path, nil, parser.SkipObjectResolution)
			if err != nil {
				return err
			}
			key := filepath.Join(filepath.Dir(path), f.Name.Name)
			groups[key] = append(groups[key], f)
		}
		return nil
	})
	if err != nil {
		panic(err)
	}
	id := func(fn *ast.FuncDecl) []any {
		pos := files.Position(fn.Name.Pos())
		path, err := filepath.Rel(root, pos.Filename)
		if err != nil {
			panic(err)
		}
		return []any{path, pos.Line, fn.Name.Name}
	}
	calls := [][]any{}
	for key, group := range groups {
		cfg := types.Config{Error: func(error) {}}
		info := types.Info{Uses: map[*ast.Ident]types.Object{}}
		_, _ = cfg.Check(key, files, group, &info)
		declarations := map[token.Pos]*ast.FuncDecl{}
		counts := map[string]int{}
		for _, file := range group {
			for _, decl := range file.Decls {
				if f, ok := decl.(*ast.FuncDecl); ok && f.Recv == nil {
					declarations[f.Name.Pos()] = f
					counts[f.Name.Name]++
				}
			}
		}
		for _, file := range group {
			for _, decl := range file.Decls {
				from, ok := decl.(*ast.FuncDecl)
				if !ok || from.Body == nil {
					continue
				}
				ast.Inspect(from.Body, func(node ast.Node) bool {
					if _, nested := node.(*ast.FuncLit); nested {
						return false
					}
					call, ok := node.(*ast.CallExpr)
					if !ok {
						return true
					}
					name, ok := call.Fun.(*ast.Ident)
					if !ok || counts[name.Name] != 1 {
						return true
					}
					if obj, ok := info.Uses[name].(*types.Func); ok {
						if to := declarations[obj.Pos()]; to != nil {
							calls = append(calls, []any{id(from), id(to), files.Position(name.Pos()).Line})
						}
					}
					return true
				})
			}
		}
	}
	if err := json.NewEncoder(os.Stdout).Encode(calls); err != nil {
		panic(err)
	}
}
