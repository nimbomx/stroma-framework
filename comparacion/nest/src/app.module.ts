import { Module } from '@nestjs/common';
import { base, cola } from './base.js';
import { CuentasModule } from './cuentas/cuentas.module.js';
import { PedidosModule } from './pedidos/pedidos.module.js';
import { ProductosModule } from './productos/productos.module.js';
import { SaludController } from './salud.controller.js';

@Module({
  imports: [base(), cola(), ProductosModule, PedidosModule, CuentasModule],
  controllers: [SaludController],
})
export class AppModule {}
