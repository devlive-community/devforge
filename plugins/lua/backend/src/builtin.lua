local function name_of(name)
  -- Writes what this Lua brings, as declarations. The IDE reads them for completion. It must not
  -- begin with a comment: `lua -e` takes that for another option.
  return type(name) == "string" and name:match("^[%a_][%w_]*$")
end
local function sorted(all)
  local names = {}
  for name in pairs(all) do if name_of(name) then names[#names + 1] = name end end
  table.sort(names)
  return names
end
print("-- devforge")
for _, name in ipairs(sorted(_G)) do
  local value = _G[name]
  if type(value) == "function" then
    print("function " .. name .. "(...) end")
  elseif type(value) == "table" and value ~= _G and name ~= "arg" then
    print(name .. " = {}")
    for _, inner in ipairs(sorted(value)) do
      if type(value[inner]) == "function" then
        print("function " .. name .. "." .. inner .. "(...) end")
      else
        print(name .. "." .. inner .. " = 0")
      end
    end
  elseif name ~= "_G" and name ~= "arg" then
    print(name .. " = 0")
  end
end
