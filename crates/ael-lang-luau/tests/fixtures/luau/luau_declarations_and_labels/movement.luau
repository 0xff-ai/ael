local Utility=require("../utility")
local deep=require("../shared/deep")
local DEFAULT_SPEED <const> = 12
local cache={}
export type Config = { speed:number }
-- @ael-label helper
local function helper()
 local message="-- @ael-label fake"
end
function Utility.run() end
function Utility:step(dt) end
local function test_movement() end