import { Body, Controller, Post } from '@nestjs/common';
import { NuevoPedidoDto } from './nuevo-pedido.dto.js';
import { PedidosService } from './pedidos.service.js';

@Controller('api/pedidos')
export class PedidosController {
  constructor(private readonly pedidos: PedidosService) {}

  @Post()
  crear(@Body() entrada: NuevoPedidoDto) {
    return this.pedidos.crear(entrada);
  }
}
