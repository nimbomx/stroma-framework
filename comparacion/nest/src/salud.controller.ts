import { setTimeout } from 'node:timers/promises';
import { Controller, Get } from '@nestjs/common';

@Controller('api')
export class SaludController {
  @Get('salud')
  salud() {
    return { ok: true };
  }

  /** Stands for a slow service outside, such as a payment. */
  @Get('espera')
  async espera() {
    await setTimeout(50);
    return { ok: true };
  }
}
