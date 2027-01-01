import { Processor, WorkerHost } from '@nestjs/bullmq';
import { Job } from 'bullmq';
import { DataSource } from 'typeorm';

@Processor('cobrar', { concurrency: Number(process.env.TRABAJOS ?? 1) })
export class CobrarProcessor extends WorkerHost {
  constructor(private readonly base: DataSource) {
    super();
  }

  async process(job: Job<{ pedido: number }>) {
    await this.base.query("UPDATE pedidos SET estado = 'cobrado' WHERE id = $1", [job.data.pedido]);
  }
}
