import { BullModule } from '@nestjs/bullmq';
import { Module } from '@nestjs/common';
import { base, cola } from './base.js';
import { CobrarProcessor } from './pedidos/cobrar.processor.js';

@Module({
  imports: [base(), cola(), BullModule.registerQueue({ name: 'cobrar' })],
  providers: [CobrarProcessor],
})
export class TrabajadorModule {}
