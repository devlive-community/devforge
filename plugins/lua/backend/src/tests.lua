-- Tells the IDE's test tree about each test: a line of `##devforge-test` and JSON. An output
-- handler for busted.
local signs = { ['"'] = '\\"', ["\\"] = "\\\\", ["\n"] = "\\n", ["\r"] = "\\r", ["\t"] = "\\t" }

local function json(value)
  if type(value) == "number" then
    return string.format("%d", value)
  elseif type(value) == "table" then
    local all = {}
    if value[1] ~= nil then
      for _, one in ipairs(value) do all[#all + 1] = json(one) end
      return "[" .. table.concat(all, ",") .. "]"
    end
    for name, one in pairs(value) do all[#all + 1] = json(name) .. ":" .. json(one) end
    return "{" .. table.concat(all, ",") .. "}"
  end
  local text = tostring(value):gsub('[%c"\\]', function(c)
    return signs[c] or string.format("\\u%04x", c:byte())
  end)
  return '"' .. text .. '"'
end

local function tell(event)
  io.stdout:write("##devforge-test ", json(event), "\n")
  io.stdout:flush()
end

return function(options)
  local busted = require "busted"
  local handler = require "busted.outputHandlers.base"()
  -- The groups around what runs now.
  local around, failed, faults = {}, {}, {}

  local function place(element)
    local names = {}
    for _, group in ipairs(around) do names[#names + 1] = group.name end
    names[#names + 1] = element.name
    local source = element.trace and (element.trace.source or element.trace.short_src) or ""
    return table.concat(names, " "), { file = (source:gsub("^@", "")), names = names }
  end

  local function group_starts(element)
    local id, location = place(element)
    local above = around[#around]
    tell { event = "started", id = id, parent = above and above.id, name = element.name, kind = "suite", location = location }
    around[#around + 1] = { id = id, name = element.name }
    return nil, true
  end

  local function group_ends()
    local group = table.remove(around)
    if group then
      tell { event = "finished", id = group.id, status = failed[group.id] and "failed" or "passed" }
    end
    return nil, true
  end

  local function test_starts(element)
    local id, location = place(element)
    local above = around[#around]
    tell { event = "started", id = id, parent = above and above.id, name = element.name, kind = "test", location = location }
    return nil, true
  end

  local function test_ends(element, _, status)
    local id = place(element)
    local ended = status == "success" and "passed" or status == "pending" and "skipped" or "failed"
    if ended == "failed" then
      for _, group in ipairs(around) do failed[group.id] = true end
    end
    local fault = faults[id] or {}
    tell { event = "finished", id = id, status = ended, millis = math.floor((element.duration or 0) * 1000 + 0.5), message = fault.message, trace = fault.trace }
    return nil, true
  end

  local function fault(element, _, message, trace)
    message = type(message) == "string" and message or message and tostring(message) or "Nil error"
    if element.descriptor == "it" then
      local first = message:match("[^\r\n]+")
      local lines = trace and trace.traceback
      faults[(place(element))] = { message = first, trace = message .. (lines and "\n" .. lines or "") }
    else
      io.stderr:write(message, "\n")
    end
    return nil, true
  end

  busted.subscribe({ "describe", "start" }, group_starts)
  busted.subscribe({ "describe", "end" }, group_ends)
  busted.subscribe({ "test", "start" }, test_starts)
  busted.subscribe({ "test", "end" }, test_ends)
  busted.subscribe({ "failure" }, fault)
  busted.subscribe({ "error" }, fault)
  return handler
end
