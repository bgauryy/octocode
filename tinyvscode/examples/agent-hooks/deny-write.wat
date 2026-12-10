(module
  ;; Static policy example; the profile filter selects write/edit calls.
  (memory (export "memory") 65 1024)
  (data (i32.const 0) "\7b\22\64\65\63\69\73\69\6f\6e\22\3a\22\64\65\6e\79\22\2c\22\6d\65\73\73\61\67\65\22\3a\22\57\72\69\74\65\73\20\61\72\65\20\64\69\73\61\62\6c\65\64\20\62\79\20\74\68\69\73\20\70\72\6f\66\69\6c\65\20\68\6f\6f\6b\2e\22\7d")
  ;; One input per fresh instance; reserve the first page for the result.
  (func (export "alloc") (param i32) (result i32) (i32.const 65536))
  (func (export "eval") (param i32 i32) (result i64)
    ;; Pointer is zero, so the packed return value is just the byte length.
    (i64.const 73)))
