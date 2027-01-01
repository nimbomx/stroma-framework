-- What wrk sends. ESCENARIO says which one. Pages and products change with each request.
math.randomseed(7)
local json = { ["Content-Type"] = "application/json" }
local hacer = {
  salud = function() return wrk.format("GET", "/api/salud") end,
  espera = function() return wrk.format("GET", "/api/espera") end,
  uno = function() return wrk.format("GET", "/api/productos/" .. math.random(1, 10000)) end,
  lista = function() return wrk.format("GET", "/api/productos?pagina=" .. math.random(1, 50)) end,
  pagina = function() return wrk.format("GET", "/tienda?pagina=" .. math.random(1, 50)) end,
  pedido = function() return wrk.format("POST", "/api/pedidos", json, '{"producto_id":' .. math.random(1, 10000) .. ',"cliente":"Ana","cantidad":3}') end,
  entrar = function() return wrk.format("POST", "/api/entrar", json, '{"correo":"ana@ejemplo.test","clave":"una-clave-larga"}') end,
}
request = hacer[os.getenv("ESCENARIO")]
done = function(s, l)
  local e = s.errors
  io.write(string.format('JSON {"n":%d,"us":%d,"p50":%.3f,"p99":%.3f,"malas":%d}\n', s.requests, s.duration,
    l:percentile(50) / 1000, l:percentile(99) / 1000, e.status + e.connect + e.read + e.write + e.timeout))
end
