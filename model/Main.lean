import Drip.Replay

/-! `drip-model` reads the stream in `docs/module.md` from standard input and prints one line for each module.
`drip-model share` does the same with lists and maps that are changed in place.
`drip-model apps` reads the calls of many apps, and prints what they give. `drip-model saved` reads what a release saved as another one does. -/

/-- Exactly `size` bytes, or fewer when the input ends. -/
partial def readExactly (input : IO.FS.Stream) (size : Nat) : IO ByteArray := do
  let rec go (done : ByteArray) : IO ByteArray := do
    if done.size ≥ size then return done
    let more ← input.read (size - done.size).toUSize
    if more.isEmpty then return done
    go (done ++ more)
  go .empty

/-- The next module, or `none` at the end of the input. -/
def nextModule (input : IO.FS.Stream) : IO (Option ByteArray) := do
  let head ← readExactly input 4
  if head.isEmpty then return none
  if head.size < 4 then throw (IO.userError "the input ends inside a length")
  let size := head[0]!.toNat + head[1]!.toNat * 256 + head[2]!.toNat * 65536 + head[3]!.toNat * 16777216
  let bytes ← readExactly input size
  if bytes.size < size then throw (IO.userError "the input ends inside a module")
  return some bytes

/-- One part of the modules, at most `size`, and its lines on their own thread. An error waits in its place, so that the
lines before it are printed first. -/
def nextPart (input : IO.FS.Stream) (size : Nat) (each : ByteArray → String) : IO (Task String × Option (Except IO.Error Unit)) := do
  let mut part := #[]
  let mut ended := none
  for _ in [0:size] do
    match ← (nextModule input).toBaseIO with
    | .ok (some bytes) => part := part.push bytes
    | .ok none => ended := some (.ok ()); break
    | .error e => ended := some (.error e); break
  return (Task.spawn fun _ => part.foldl (fun out bytes => out ++ each bytes) "", ended)

partial def main (args : List String) : IO Unit := do
  let (size, each) := if args = ["apps"] then (4, Drip.appLines)
    else
      let line := if args = ["saved"] then Drip.Saved.line else if args = ["share"] then Drip.Share.line else Drip.line
      (200, fun bytes => (line bytes).push '\n')
  let input ← IO.getStdin
  let output ← IO.getStdout
  -- A few parts at a time, which keeps memory low.
  let mut ended := none
  while ended.isNone do
    let mut parts := #[]
    while ended.isNone && parts.size < 64 do
      let (part, last) ← nextPart input size each
      parts := parts.push part
      ended := last
    for part in parts do output.putStr part.get
  output.flush
  if let some (.error e) := ended then throw e
