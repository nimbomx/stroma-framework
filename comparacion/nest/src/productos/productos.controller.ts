import { Controller, DefaultValuePipe, Get, Param, ParseIntPipe, Query, Render } from '@nestjs/common';
import { ProductosService } from './productos.service.js';

const Pagina = () => Query('pagina', new DefaultValuePipe(1), ParseIntPipe);

@Controller()
export class ProductosController {
  constructor(private readonly productos: ProductosService) {}

  @Get('api/productos')
  async lista(@Pagina() pagina: number) {
    return { pagina, productos: await this.productos.lista(pagina) };
  }

  @Get('api/productos/:id')
  uno(@Param('id', ParseIntPipe) id: number) {
    return this.productos.uno(id);
  }

  @Get('api/orm/productos')
  async listaOrm(@Pagina() pagina: number) {
    return { pagina, productos: await this.productos.listaOrm(pagina) };
  }

  @Get('api/orm/productos/:id')
  unoOrm(@Param('id', ParseIntPipe) id: number) {
    return this.productos.unoOrm(id);
  }

  @Get('tienda')
  @Render('tienda')
  async pagina(@Pagina() pagina: number) {
    return { layout: false, siguiente: pagina + 1, productos: await this.productos.lista(pagina) };
  }
}
