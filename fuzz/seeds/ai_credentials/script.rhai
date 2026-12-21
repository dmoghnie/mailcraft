let key = "fAkE0nly4fuzzSeedNotAKey0123456789abcd";
let r = http(#{url: "https://api.example.com/items", headers: #{"x-api-key": key}});
parse_json(r.body)
