import 'reflect-metadata';
import { NestFactory } from '@nestjs/core';
import { TrabajadorModule } from './trabajador.module.js';

// The jobs run in their own process, as in the other two.
const app = await NestFactory.createApplicationContext(TrabajadorModule, { logger: ['error', 'warn'] });
app.enableShutdownHooks();
