--!strict
--!native
--!optimize 2
type Card = { title: number, body: number, likes: number }

local function fib(n: number): number
	if n < 2 then return n end
	return fib(n - 1) + fib(n - 2)
end
local function sum(n: number): number
	local t = 0
	for i = 0, n - 1 do t += i % 7 end
	return t
end
local function sort(xs: { number }): number
	for i = 0, 399 do table.insert(xs, (i * 7919) % 1009) end
	for _ = 1, 400 do
		for j = 1, 399 do
			if xs[j] > xs[j + 1] then
				local t = xs[j]
				xs[j] = xs[j + 1]
				xs[j + 1] = t
			end
		end
	end
	-- Largest when they are in order, so it shows a wrong result.
	local t = 0
	for i = 1, 400 do t += (i - 1) * xs[i] end
	return t
end
local function total(cards: { Card }): number
	local t = 0
	for _, c in cards do t += c.likes end
	return t
end
local function column(b: buffer, n: number): number
	local t = 0
	for i = 0, n - 1 do t += buffer.readf64(b, i * 8) end
	return t
end
local function decimals(n: number): number
	local t = 0
	for i = 0, n - 1 do t = t * 0.999 + i * 0.5 end
	return t
end

local cards: { Card } = {}
local likes = buffer.create(80000)
for i = 0, 9999 do
	table.insert(cards, { title = 1, body = 2, likes = i })
	buffer.writef64(likes, i * 8, i)
end
local xs: { number } = {}
local function time(name: string, want: number?, f: () -> number)
	local ts: { number } = {}
	local got = 0
	for _ = 1, 101 do
		table.clear(xs)
		local t = os.clock()
		got = f()
		table.insert(ts, os.clock() - t)
	end
	assert(want == nil or got == want, name)
	table.sort(ts)
	print(string.format("  %-9s %9.2f us  %.17g", name, ts[51] * 1e6, got))
end
time("calls", 196418, function() return fib(27) end)
time("loop", nil, function() return sum(1000000) end)
time("sort", nil, function() return sort(xs) end)
for i = 1, 399 do assert(xs[i] <= xs[i + 1]) end
time("fields", 49995000, function() return total(cards) end)
time("column", 49995000, function() return column(likes, 10000) end)
time("decimals", nil, function() return decimals(1000000) end)
local function dsum(n: number): number
	local t = 0
	for i = 0, n - 1 do t += i * 0.5 end
	return t
end
time("dsum", nil, function() return dsum(1000000) end)
