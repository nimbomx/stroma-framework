import { Module } from '@nestjs/common';
import { CuentasController } from './cuentas.controller.js';

@Module({ controllers: [CuentasController] })
export class CuentasModule {}
