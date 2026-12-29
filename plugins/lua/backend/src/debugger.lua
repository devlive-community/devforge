-- The part of the debugger that is in the program: Lua runs it first (`LUA_INIT`). It stops the
-- program by a hook on every line and tells what is there. It hears from the IDE through a
-- program of the plugin's whose output it reads, and tells it through another it writes to, for
-- Lua itself has no network. For Lua 5.1 to 5.4 and LuaJIT.
local port, helper = os.getenv("DEVFORGE_LUA_PORT"), os.getenv("DEVFORGE_LUA_HELPER")
local flag, folder = os.getenv("DEVFORGE_LUA_FLAG"), os.getenv("DEVFORGE_LUA_FOLDER")

-- What the user's own LUA_INIT says still runs.
local function own_init()
  local own = os.getenv("DEVFORGE_LUA_INIT")
  if not own then return end
  if own:sub(1, 1) == "@" then return dofile(own:sub(2)) end
  return assert((loadstring or load)(own, "=LUA_INIT"))()
end

if not (port and helper and flag and io.popen and debug and debug.sethook) then return own_init() end

local windows = package.config:sub(1, 1) == "\\"
local function command(what)
  if windows then return ('""%s" %s %s"'):format(helper, what, port) end
  return ("'%s' %s %s"):format(helper:gsub("'", "'\\''"), what, port)
end

-- Closed in the reverse order: the first ends once the second has.
local hears = io.popen(command("--debug-hear"), "r")
-- A program that a debugged one starts is not debugged itself.
if not hears or hears:read("*l") ~= "ready" then
  if hears then hears:close() end
  return own_init()
end
flag = flag .. ".on"
local tells = io.popen(command("--debug-tell"), "w")

local getinfo, getlocal, getupvalue = debug.getinfo, debug.getlocal, debug.getupvalue
local setlocal, setupvalue, sethook = debug.setlocal, debug.setupvalue, debug.sethook
local running, status, create, resume = coroutine.running, coroutine.status, coroutine.create, coroutine.resume
local open, stdout, stderr = io.open, io.stdout, io.stderr
local type, tostring, pairs, next, select, pcall, error = type, tostring, pairs, next, select, pcall, error
local rawget, rawequal, setmetatable, getmetatable = rawget, rawequal, setmetatable, debug.getmetatable
local unpack, concat, sort = table.unpack or unpack, table.concat, table.sort
local format, byte, sub = string.format, string.byte, string.sub
local gsub, gmatch, match, lower = string.gsub, string.gmatch, string.match, string.lower
local rawlen = rawlen or function(value) return #value end
local floor, tonumber, char, loads, setfenv = math.floor, tonumber, string.char, loadstring or load, setfenv
local globals = _G

-- Compiled code calls no hooks.
if jit then jit.off() end
stdout:setvbuf("line")

-- ---- Telling ----

local signs = { ['"'] = '\\"', ["\\"] = "\\\\", ["\n"] = "\\n", ["\r"] = "\\r", ["\t"] = "\\t" }
local function quoted(text)
  return '"' .. gsub(text, '[%c"\\]', function(c) return signs[c] or format("\\u%04x", byte(c)) end) .. '"'
end

local function json(value)
  if type(value) == "number" then return format("%d", value) end
  if type(value) == "boolean" then return tostring(value) end
  if type(value) ~= "table" then return quoted(value) end
  local all = {}
  if value.list then
    for at = 1, #value.list do all[at] = json(value.list[at]) end
    return "[" .. concat(all, ",") .. "]"
  end
  for name, one in pairs(value) do all[#all + 1] = quoted(name) .. ":" .. json(one) end
  return "{" .. concat(all, ",") .. "}"
end

local function tell(message)
  tells:write(json(message), "\n")
  tells:flush()
end

-- ---- Files and breakpoints ----

-- This file is none of the program's: no step stops in it.
local own = getinfo(1, "S").source
local paths = { [own] = false }
local function path_of(source)
  local path = paths[source]
  if path ~= nil then return path end
  path = false
  if sub(source, 1, 1) == "@" then
    path = sub(source, 2)
    if windows then path = gsub(path, "\\", "/") end
    if not match(path, "^/") and not match(path, "^%a:") then path = folder .. "/" .. path end
    local parts = {}
    for part in gmatch(path, "[^/]+") do
      if part == ".." then parts[#parts] = nil elseif part ~= "." then parts[#parts + 1] = part end
    end
    path = (sub(path, 1, 1) == "/" and "/" or "") .. concat(parts, "/")
  end
  paths[source] = path
  return path
end
local function key(path) return windows and lower(path) or path end

-- By file, then by line; and how many there are at a line of any file.
local breakpoints, lines = {}, {}
local function clear(path)
  for line in pairs(breakpoints[key(path)] or {}) do
    lines[line] = lines[line] > 1 and lines[line] - 1 or nil
  end
  breakpoints[key(path)] = nil
end
local function set(path, line, condition, log)
  local own = breakpoints[key(path)] or {}
  breakpoints[key(path)] = own
  if not own[line] then lines[line] = (lines[line] or 0) + 1 end
  own[line] = { condition = condition ~= "" and condition, log = log ~= "" and log }
end

-- ---- The stack ----

-- How many functions there are around the caller.
local function depth()
  local level = 2
  while getinfo(level, "l") do level = level + 1 end
  return level - 2
end

-- The functions of Lua from the one at `level` of the caller on, with their variables. `up` is
-- how far each is from the outermost, which stays the same however deep this file itself is.
local function read_stack(level)
  local frames, total = {}, depth()
  level = level + 1
  while true do
    local info = getinfo(level, "nSlf")
    if not info then break end
    if info.source ~= own and info.what ~= "C" and info.what ~= "tail" and info.currentline >= 0 then
      local frame = { info = info, up = total - level + 1, locals = {}, ups = {} }
      local index = 1
      while true do
        local name, value = getlocal(level, index)
        if not name then break end
        if sub(name, 1, 1) ~= "(" then
          frame.locals[#frame.locals + 1] = { name = name, value = value, index = index }
        end
        index = index + 1
      end
      index = -1
      while true do
        local name, value = getlocal(level, index)
        if not name then break end
        frame.locals[#frame.locals + 1] = { name = "...[" .. -index .. "]", value = value }
        index = index - 1
      end
      index = 1
      while true do
        local name, value = getupvalue(info.func, index)
        if not name then break end
        if name ~= "" then frame.ups[#frame.ups + 1] = { name = name, value = value, index = index } end
        index = index + 1
      end
      frames[#frames + 1] = frame
    end
    level = level + 1
  end
  return frames
end

-- The variable `name` of `frame`: the innermost of that name.
local function find(frame, name)
  for at = #frame.locals, 1, -1 do
    if frame.locals[at].name == name then return frame.locals[at], true end
  end
  for at = 1, #frame.ups do
    if frame.ups[at].name == name then return frame.ups[at], false end
  end
end

-- Runs `text` as if it were written in `frame`: its values, or false and why not.
local function evaluate(frame, text)
  local surrounding = globals
  if frame then
    local env = find(frame, "_ENV")
    if env then surrounding = env.value elseif getfenv then surrounding = getfenv(frame.info.func) end
  end
  local env = setmetatable({}, {
    __index = function(_, name)
      local found = frame and find(frame, name)
      if found then return found.value end
      return surrounding[name]
    end,
    __newindex = function(_, name, value)
      local found, is_local
      if frame then found, is_local = find(frame, name) end
      if not found then
        surrounding[name] = value
        return
      end
      found.value = value
      if is_local then
        setlocal(depth() - frame.up + 1, found.index, value)
      else
        setupvalue(frame.info.func, found.index, value)
      end
    end,
  })
  local function compile(code)
    if setfenv then
      local made, why = loads(code, "=expression")
      return made and setfenv(made, env), why
    end
    return loads(code, "=expression", "t", env)
  end
  local made = compile("return " .. text)
  local why
  if not made then made, why = compile(text) end
  if not made then return false, why end
  return pcall(made)
end

-- ---- Values ----

local function shown(value, inner)
  local kind = type(value)
  if kind == "string" then
    local text = #value > 2000 and sub(value, 1, 2000) .. "…" or value
    return quoted(text)
  end
  if kind ~= "table" then
    local fine, text = pcall(tostring, value)
    return fine and type(text) == "string" and text or kind
  end
  local meta = getmetatable(value)
  if type(meta) == "table" and rawget(meta, "__tostring") then
    local fine, text = pcall(tostring, value)
    if fine and type(text) == "string" then return text end
  end
  if inner then return "{…}" end
  local parts, count = {}, rawlen(value)
  for name, one in next, value do
    if #parts == 5 then
      parts[6] = "…"
      break
    end
    local listed = type(name) == "number" and name >= 1 and name <= count and floor(name) == name
    parts[#parts + 1] = (listed and "" or (type(name) == "string" and name or "[" .. shown(name, true) .. "]") .. " = ") .. shown(one, true)
  end
  return "{" .. concat(parts, ", ") .. "}"
end

-- What the IDE may look into while the program is stopped, by reference.
local references = {}
local function refer(what)
  references[#references + 1] = what
  return #references
end

local function variable(name, value, path)
  local meta = type(value) ~= "string" and getmetatable(value)
  local inside = type(value) == "table" and (next(value) ~= nil or meta) or type(value) == "userdata" and type(meta) == "table"
  return {
    name = name,
    value = shown(value),
    type = type(value),
    variablesReference = inside and refer({ value = value, path = path }) or 0,
    evaluateName = path,
  }
end

local MOST = 1000
local function look_into(reference)
  local what, all = references[reference], {}
  if not what then return all end
  if what.variables then
    for at = 1, #what.variables do
      local one = what.variables[at]
      all[at] = variable(one.name, one.value, match(one.name, "^[%a_][%w_]*$"))
    end
    return all
  end
  if type(what.value) == "table" then
    local names, left = {}, MOST
    for name in next, what.value do
      left = left - 1
      if left < 0 then break end
      names[#names + 1] = name
    end
    sort(names, function(a, b)
      if type(a) == type(b) and (type(a) == "number" or type(a) == "string") then return a < b end
      return type(a) == "number" and type(b) ~= "number" or type(a) == "string" and type(b) ~= "number" and type(b) ~= "string"
    end)
    for at = 1, #names do
      local name, path = names[at], nil
      if what.path then
        if type(name) == "string" and match(name, "^[%a_][%w_]*$") then
          path = what.path .. "." .. name
        elseif type(name) == "number" or type(name) == "boolean" or type(name) == "string" then
          path = what.path .. "[" .. (type(name) == "string" and format("%q", name) or tostring(name)) .. "]"
        end
      end
      all[at] = variable(type(name) == "string" and name or "[" .. shown(name, true) .. "]", rawget(what.value, name), path)
    end
    if left < 0 then all[#all + 1] = { name = "…", value = "", type = "", variablesReference = 0 } end
  end
  local meta = getmetatable(what.value)
  if type(meta) == "table" then all[#all + 1] = variable("(metatable)", meta) end
  return all
end

-- ---- Commands ----

local last_done, pausing = 0, false
-- What a step goes by: `into`, `over` or `out` of the function so deep in that coroutine.
local step
local frames

local answers = {
  stack = function()
    local all = {}
    for at = 1, #frames do
      local info = frames[at].info
      local name = info.what == "main" and "main chunk" or info.name or "(anonymous)"
      local path = path_of(info.source)
      all[at] = { id = at, name = name, line = info.currentline, column = 1, path = path or nil, source = info.short_src }
    end
    return all
  end,
  scopes = function(frame)
    frame = frames[tonumber(frame)]
    if not frame then return {} end
    local ups, all = {}, { { name = "Local", variablesReference = refer({ variables = frame.locals }), expensive = false } }
    for at = 1, #frame.ups do
      if frame.ups[at].name ~= "_ENV" then ups[#ups + 1] = frame.ups[at] end
    end
    if #ups > 0 then all[2] = { name = "Upvalue", variablesReference = refer({ variables = ups }), expensive = false } end
    all[#all + 1] = { name = "Global", variablesReference = refer({ value = globals, path = "_G" }), expensive = true }
    return all
  end,
  variables = function(reference) return look_into(tonumber(reference)) end,
}

local function split(line)
  local all = {}
  for part in gmatch(line .. "\t", "(.-)\t") do
    all[#all + 1] = gsub(part, "%%(%x%x)", function(code) return char(tonumber(code, 16)) end)
  end
  return all
end

-- Does what the IDE says until the program goes on. `stopped` is how deep it is where the user
-- looks at it; without it only changes are taken, up to the one numbered `last`.
local function listen(stopped, last)
  while true do
    local line = hears:read("*l")
    if not line then
      -- Nobody debugs any more.
      sethook()
      breakpoints, lines, step = {}, {}, nil
      return
    end
    local said = split(line)
    local what = said[1]
    if what == "clear" then
      clear(said[2])
    elseif what == "break" then
      set(said[2], tonumber(said[3]), said[4], said[5])
    elseif what == "pause" then
      pausing = not stopped
    elseif what == "done" then
      last_done = tonumber(said[2])
      if last and last_done >= last then return end
    elseif what == "go" then
      step = said[2] ~= "on" and { how = said[2], depth = stopped or 0, thread = running() or "main" } or nil
      return
    elseif what == "evaluate" then
      local result = { pcall(evaluate, frames[tonumber(said[3])], said[4]) }
      if result[1] and result[2] then
        local one = variable("", result[3], match(said[4], "^[%a_][%w_%.]*$"))
        for at = 4, #result do one.value = one.value .. ", " .. shown(result[at]) end
        tell({ id = tonumber(said[2]), body = { result = one.value, type = one.type, variablesReference = one.variablesReference } })
      else
        tell({ id = tonumber(said[2]), error = tostring(result[1] and result[3] or result[2]) })
      end
    elseif answers[what] then
      tell({ id = tonumber(said[2]), body = { all = { list = answers[what](said[3]) } } })
    end
  end
end

-- ---- The hook ----

local counted, busy = 0, false
local function changes()
  local file = open(flag, "r")
  local number = file and tonumber(file:read("*l") or "") or 0
  if file then file:close() end
  if number > last_done then listen(nil, number) end
end

-- Whether a breakpoint of `path` at `line` stops here; what it logs is written.
local function hit(path, line, level)
  local own = breakpoints[key(path)]
  local breakpoint = own and own[line]
  if not breakpoint then return false end
  if not breakpoint.condition and not breakpoint.log then return true end
  local frame = read_stack(level + 1)[1]
  if breakpoint.condition then
    local fine, value = evaluate(frame, breakpoint.condition)
    if not fine or not value then return false end
  end
  if not breakpoint.log then return true end
  stdout:write((gsub(breakpoint.log, "{([^{}]*)}", function(text)
    local fine, value = evaluate(frame, text)
    if type(value) == "string" then return value end
    return fine and shown(value) or "<" .. tostring(value) .. ">"
  end)), "\n")
  return false
end

-- Whether the step ends here, asked `above` functions from the program's own.
local function stepped(above)
  if not step then return false end
  if step.how == "into" then return true end
  local thread = running() or "main"
  if select(2, running()) then thread = "main" end
  if thread ~= step.thread then
    -- The one stepped in gave way to this one, or ended.
    return step.thread ~= "main" and status(step.thread) ~= "normal"
  end
  local now = depth() - 1 - above
  return now < step.depth or step.how == "over" and now == step.depth
end

local hook
-- The line it stopped in the middle of: Lua tells of it once more.
local again
-- Whether to stop at what is no new line: after the function stepped out of has returned, the
-- next thing its caller does.
local function returned(event)
  local back = step and step.how == "back"
  if event == "count" then
    if not back then sethook(hook, "l") end
    return back and stepped(2)
  end
  if step and step.how == "out" and depth() - 2 == step.depth and not back then
    local thread, is_main = running()
    if step.thread == ((is_main or not thread) and "main" or thread) then
      step.how = "back"
      sethook(hook, "l", 1)
    end
  end
  return false
end

function hook(event, line)
  -- A coroutine that an evaluated expression runs.
  if busy then return end
  if event ~= "line" then
    if not returned(event) then return end
    line = getinfo(2, "l").currentline
    again = line
  else
    local same = again == line
    again = nil
    if same then return end
  end
  counted = counted + 1
  if counted >= 2000 then
    counted = 0
    changes()
  end
  if not (step or pausing or lines[line]) then return end
  busy = true
  local path = path_of(getinfo(2, "S").source)
  local reason
  if event == "line" and lines[line] and path and hit(path, line, 2) then
    reason = "breakpoint"
  elseif pausing then
    reason = "pause"
  elseif path and (event == "count" or stepped(1)) then
    reason = "step"
  end
  if not reason then
    busy = false
    return
  end
  pausing, step = false, nil
  frames, references = read_stack(2), {}
  stdout:flush()
  tell({ event = "stopped", reason = reason })
  listen(depth() - 1)
  if step then
    local thread, is_main = running()
    step.thread = (is_main or not thread) and "main" or thread
  end
  if step and step.how == "out" then sethook(hook, "lr") elseif event == "count" then sethook(hook, "l") end
  frames, references, busy = nil, {}, false
end

-- A coroutine has a hook of its own.
if not jit then
  coroutine.create = function(body)
    local made = create(body)
    if debug.gethook() == hook then sethook(made, hook, "l") end
    return made
  end
  coroutine.wrap = function(body)
    local made = coroutine.create(body)
    local function passed(fine, ...)
      if fine then return ... end
      return error((...), 0)
    end
    return function(...) return passed(resume(made, ...)) end
  end
end

stderr:write("Debugger listening on 127.0.0.1:", port, "\n")
stderr:flush()
listen()
own_init()
sethook(hook, "l")
