import 'reflect-metadata';
import cluster from 'node:cluster';
import { join } from 'node:path';
import { ValidationPipe } from '@nestjs/common';
import { NestFactory } from '@nestjs/core';
import { NestNodeApplication, NodeAdapter } from '@nestjs/platform-node';
import pg from 'pg';
import { AppModule } from './app.module.js';

// BIGINT arrives as text. No number here is above 2^53.
pg.types.setTypeParser(20, Number);

async function bootstrap() {
  const app = await NestFactory.create<NestNodeApplication>(AppModule, new NodeAdapter(), {
    logger: ['error', 'warn'],
  });
  app.useGlobalPipes(new ValidationPipe({ transform: true, errorHttpStatusCode: 422 }));
  app.setBaseViewsDir(join(import.meta.dirname, '..', 'views'));
  app.setViewEngine('hbs');
  app.enableShutdownHooks();
  await app.listen(process.env.PORT ?? 3000);
}

// One process for each processor: Node runs JavaScript on one thread.
const procesos = Number(process.env.PROCESOS ?? 1);
if (procesos > 1 && cluster.isPrimary) {
  for (let i = 0; i < procesos; i++) cluster.fork();
} else {
  await bootstrap();
}
