(component
  (import "lyracord:plugin/host@1.0.0" (instance $host
    (export "log" (func (param "message" string)))
    (export "storage-set" (func (param "key" string) (param "value" (list u8)) (result (result))))))
  (core module $heap
    (memory (export "memory") 1)
    (func (export "realloc") (param i32 i32 i32 i32) (result i32) i32.const 8192))
  (core instance $h (instantiate $heap))
  (alias core export $h "memory" (core memory $m))
  (alias core export $h "realloc" (core func $alloc))
  (alias export $host "log" (func $log))
  (core func $hostlog (canon lower (func $log) (memory $m)))
  (alias export $host "storage-set" (func $set-value))
  (core func $hostset (canon lower (func $set-value) (memory $m)))
  (core module $guest
    (import "h" "memory" (memory 1))
    (import "h" "log" (func $log (param i32 i32)))
    (import "h" "set" (func $set (param i32 i32 i32 i32) (result i32)))
    (table 1 funcref)
    (data (i32.const 1024) "@MANIFEST@")
    (data (i32.const 64) "edited")
    (func $recurse (result i32) call $recurse i32.const 1 i32.add)
    (func (export "manifest") (result i32)
      @MANIFEST_BODY@
      i32.const 0 i32.const 1024 i32.store
      i32.const 4 i32.const @LENGTH@ i32.store i32.const 0)
    ;; Re-enabling a reused instance must fail the fixture.
    (func (export "enable")
      i32.const 128 i32.load if unreachable end
      i32.const 128 i32.const 1 i32.store @ENABLE@)
    (func (export "disable") @DISABLE@)
    (func (export "changed") @CHANGED@)
    (func (export "message") (param i64 i32 i32 i32) (result i32)
      @MESSAGE@
      i32.const 16 i32.const 0 i32.store
      i32.const 20 i32.const 1 i32.store
      i32.const 24 i32.const 64 i32.store
      i32.const 28 i32.const 6 i32.store i32.const 16)
    (func (export "upload") (param i32 i32) (result i32)
      @UPLOAD@ i32.const 16 i32.const 1 i32.store i32.const 16)
    (func (export "typing") (param i64) (result i32) @TYPING@ i32.const 1))
  (core instance $g (instantiate $guest (with "h" (instance
    (export "memory" (memory $m)) (export "log" (func $hostlog)) (export "set" (func $hostset))))))
  (func (export "manifest") (result string) (canon lift (core func $g "manifest") (memory $m)))
  (func (export "enable") (canon lift (core func $g "enable")))
  (func (export "disable") (canon lift (core func $g "disable")))
  (func (export "settings-changed") (canon lift (core func $g "changed")))
  (func (export "message-send") (param "channel" u64) (param "edit" bool) (param "text" string)
    (result (result (option string))) (canon lift (core func $g "message") (memory $m) (realloc $alloc)))
  (func (export "upload-name") (param "name" string)
    (result (result (option string))) (canon lift (core func $g "upload") (memory $m) (realloc $alloc)))
  (func (export "typing") (param "channel" u64) (result bool) (canon lift (core func $g "typing"))))
