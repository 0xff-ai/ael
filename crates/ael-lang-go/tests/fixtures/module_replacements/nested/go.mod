module example.com/old

require example.com/new v1.2.3
replace example.com/new v1.2.4 => ../incorrect
replace example.com/new v1.2.3 => "../provider" // workspace replacement
