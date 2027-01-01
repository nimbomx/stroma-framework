import { BullModule } from '@nestjs/bullmq';
import { Module } from '@nestjs/common';
import { PedidosController } from './pedidos.controller.js';
import { PedidosService } from './pedidos.service.js';

@Module({
  imports: [BullModule.registerQueue({ name: 'cobrar' })],
  controllers: [PedidosController],
  providers: [PedidosService],
})
export class PedidosModule {}
