local function outer(flag)
  if not flag then
    local f = function()
      -- @ael-label inner
      work()
    end
    f()
  end
end
