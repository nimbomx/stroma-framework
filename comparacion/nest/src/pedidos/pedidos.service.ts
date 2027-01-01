import { InjectQueue } from '@nestjs/bullmq';
import { Injectable, NotFoundException } from '@nestjs/common';
import { Queue } from 'bullmq';
import { DataSource } from 'typeorm';
import { NuevoPedidoDto } from './nuevo-pedido.dto.js';

@Injectable()
export class PedidosService {
  constructor(
    private readonly base: DataSource,
    @InjectQueue('cobrar') private readonly cola: Queue,
  ) {}

  async crear(n: NuevoPedidoDto) {
    const pedido = await this.base.transaction(async (tx) => {
      const [producto] = await tx.query('SELECT precio FROM productos WHERE id = $1', [n.producto_id]);
      if (!producto) throw new NotFoundException();
      const [fila] = await tx.query(
        'INSERT INTO pedidos (producto_id, cliente, cantidad, total) VALUES ($1, $2, $3, $4) RETURNING id, producto_id, cliente, cantidad, total, estado',
        [n.producto_id, n.cliente, n.cantidad, producto.precio * n.cantidad],
      );
      return fila;
    });
    // After the commit: BullMQ has its own connection.
    await this.cola.add('cobrar', { pedido: pedido.id }, { removeOnComplete: true });
    return pedido;
  }
}
