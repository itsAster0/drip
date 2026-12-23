/-! What Lean has no function for: the exact rest of two decimals, and the shortest text of one. Both use whole numbers, so
nothing is rounded on the way. -/

namespace Drip

/-- A number above zero that isn't infinite is `m * 2^e`. The last part is whether the next smaller number is only half as far
away as the next larger one. -/
def parts (x : Float) : Nat × Int × Bool :=
  let bits := x.toBits.toNat
  let exponent : Nat := bits / 2 ^ 52 % 2 ^ 11
  let m : Nat := bits % 2 ^ 52
  if exponent = 0 then (m, -1074, false) else (m + 2 ^ 52, (exponent : Int) - 1075, m = 0 && exponent > 1)

def isNegative (x : Float) : Bool := x.toBits.toNat ≥ 2 ^ 63

/-- `|x|` without its largest multiple of `|y|`, for two numbers that aren't zero or infinite. It is less than `2^53` times the
smaller power of 2, so it has a `Float` of its own. -/
def exactRest (x y : Float) : Float :=
  let (m, e, _) := parts x
  let (n, d, _) := parts y
  let low := min e d
  (Float.ofNat ((m * 2 ^ (e - low).toNat) % (n * 2 ^ (d - low).toNat))).scaleB low

/-- `RemN` -/
def remNum (x y : Float) : Float :=
  if x.isNaN || y.isNaN || x.isInf || y == 0 then 0.0 / 0.0
  else
    let rest := if y.isInf || x == 0 then x.abs else exactRest x y
    if rest == 0 then (if y < 0 then -0.0 else 0.0)
    else
      let rest := if x < 0 then -rest else rest
      if (rest < 0) != (y < 0) then rest + y else rest

/-- The digits `t` and the place `p` so that `t * 10^p` reads back as the number, with `p` as large as possible, which means the
fewest digits. Of two such `t` it is the closer one, and the larger one when both are as close. -/
def digits (m : Nat) (e : Int) (half : Bool) : Nat → Int → Nat × Int
  | 0, p => (0, p) -- 17 digits are always enough, so it never gets here.
  | tries + 1, p =>
    -- In quarters of `2^e`, the numbers from `4 * m - 2` to `4 * m + 2` read back as `m`: the ends too when `m` is even.
    let two := e - 2
    let binary := 2 ^ two.toNat * 10 ^ (-p).toNat
    let decimal := 2 ^ (-two).toNat * 10 ^ p.toNat
    let value := 4 * m * binary
    let low := (4 * m - if half then 1 else 2) * binary
    let high := (4 * m + 2) * binary
    let fits (t : Nat) : Bool :=
      if m % 2 = 0 then low ≤ t * decimal && t * decimal ≤ high else low < t * decimal && t * decimal < high
    let t := value / decimal
    let upCloser := (t + 1) * decimal - value ≤ value - t * decimal
    if fits (t + 1) && (upCloser || !fits t) then (t + 1, p)
    else if fits t then (t, p)
    else digits m e half tries (p - 1)

/-- `NumT` -/
def numText (x : Float) : String :=
  if x.isNaN then "NaN"
  else
    let sign := if isNegative x then "-" else ""
    if x.isInf then sign ++ "inf"
    else if x == 0 then sign ++ "0"
    else
      let (m, e, half) := parts x
      -- No power of 10 above this one is less than the number.
      let top := (e + Nat.log2 m + 1) * 30103 / 100000 + 2
      let (t, p) := digits m e half 30 top
      let all := (toString t).toList
      if 0 ≤ p then sign ++ String.ofList (all ++ .replicate p.toNat '0')
      else
        let after := (-p).toNat
        let all := .replicate (after + 1 - all.length) '0' ++ all
        sign ++ String.ofList (all.take (all.length - after) ++ '.' :: all.drop (all.length - after))

end Drip
