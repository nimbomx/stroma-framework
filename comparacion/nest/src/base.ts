import { BullModule } from '@nestjs/bullmq';
import { TypeOrmModule } from '@nestjs/typeorm';
import { createPostgresBackend } from 'bullmq';
import { Categoria, Producto } from './productos/producto.entity.js';

const url = process.env.DATABASE_URL ?? 'postgres://localhost/tienda_nest';

export const base = () =>
  TypeOrmModule.forRoot({
    type: 'postgres',
    url,
    entities: [Categoria, Producto],
    poolSize: Number(process.env.CONEXIONES ?? 10),
  });

/** Redis is what BullMQ uses by default. PostgreSQL is its other backend. */
export const cola = () => {
  if (process.env.REDIS_URL) {
    return BullModule.forRoot({ connection: { url: process.env.REDIS_URL } });
  }
  const u = new URL(url);
  return BullModule.forRoot({
    backendFactory: createPostgresBackend,
    connection: {
      host: u.hostname,
      port: Number(u.port || 5432),
      user: u.username,
      password: u.password,
      database: u.pathname.slice(1),
      migrate: true,
    } as never,
  });
};
