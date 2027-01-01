import { timingSafeEqual } from 'node:crypto';
import { Body, Controller, HttpCode, NotFoundException, Post, UnauthorizedException } from '@nestjs/common';
import argon2 from 'argon2';
import { IsNotEmpty, IsString } from 'class-validator';
import { DataSource } from 'typeorm';

export class EntradaDto {
  @IsString()
  @IsNotEmpty()
  correo: string;

  @IsString()
  @IsNotEmpty()
  clave: string;
}

@Controller('api/entrar')
export class CuentasController {
  constructor(private readonly base: DataSource) {}

  /** Argon2id with the cost of the other two: 19 MB and 2 passes. */
  @Post()
  @HttpCode(200)
  async entrar(@Body() e: EntradaDto) {
    const [cuenta] = await this.base.query('SELECT sal, clave FROM cuentas WHERE correo = $1', [e.correo]);
    if (!cuenta) throw new NotFoundException();
    const suya = await argon2.hash(e.clave, {
      type: argon2.argon2id, memoryCost: 19456, timeCost: 2, parallelism: 1, hashLength: 32, salt: Buffer.from(cuenta.sal), raw: true,
    });
    if (!timingSafeEqual(suya, Buffer.from(cuenta.clave, 'hex'))) throw new UnauthorizedException('Correo o contraseña incorrectos.');
    return { ok: true };
  }
}
