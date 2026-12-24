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

/-- The digits that this begins with, as one number after `all`, how many they are, and what follows. -/
def readDigits : List Char → (all count : Nat) → Nat × Nat × List Char
  | [], all, count => (all, count, [])
  | c :: rest, all, count =>
    if c.isDigit then readDigits rest (10 * all + (c.toNat - 48)) (count + 1) else (all, count, c :: rest)

/-- Whether this begins with a `-`, and what is after the sign, if there is one. -/
def readSign : List Char → Bool × List Char
  | '-' :: rest => (true, rest)
  | '+' :: rest => (false, rest)
  | rest => (false, rest)

/-- The number that is closest to `t * 10^p`, and of two the one with an even last bit. -/
def closest (t : Nat) (p : Int) : Float :=
  -- How many digits it has before the point, so that no power of 10 here is much larger than any number.
  let size := (toString t).length + p
  if t = 0 || size < -330 then 0.0
  else if size > 310 then 1.0 / 0.0
  else
    let top := t * 10 ^ p.toNat
    let low := 10 ^ (-p).toNat
    -- `m * 2^e` with all 53 bits of `m`, or fewer next to zero, where `e` can't be less.
    let near : Int := (Nat.log2 top : Int) - Nat.log2 low - 52
    let e := max (-1074) (if top * 2 ^ (-near).toNat < 2 ^ 52 * low * 2 ^ near.toNat then near - 1 else near)
    let top := top * 2 ^ (-e).toNat
    let low := low * 2 ^ e.toNat
    let m := top / low
    let rest := 2 * (top % low)
    let m := if rest > low || rest = low && m % 2 = 1 then m + 1 else m
    -- The first bit of `m` counts one more for the exponent, and so does rounding up to `2^53`.
    let bits := (e + 1074).toNat * 2 ^ 52 + m
    Float.ofBits (min bits (2047 * 2 ^ 52)).toUInt64

/-- `ReadN` -/
def readNum (text : String) : Float :=
  let none := 0.0 / 0.0
  let (minus, rest) := readSign text.toList
  let (whole, before, rest) := readDigits rest 0 0
  let (all, after, rest) := match rest with
    | '.' :: rest => readDigits rest whole 0
    | rest => (whole, 0, rest)
  let number (p : Int) := let x := closest all (p - after); if minus then -x else x
  if before + after = 0 then none
  else match rest with
    | [] => number 0
    | c :: rest =>
      let (less, rest) := readSign rest
      let (p, count, rest) := readDigits rest 0 0
      if (c = 'e' || c = 'E') && count > 0 && rest.isEmpty then number (if less then -p else p) else none

end Drip
