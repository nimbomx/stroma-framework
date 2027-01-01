import { IsInt, IsNotEmpty, IsString, Max, MaxLength, Min } from 'class-validator';

export class NuevoPedidoDto {
  @IsInt()
  producto_id: number;

  @IsString()
  @IsNotEmpty()
  @MaxLength(80)
  cliente: string;

  @IsInt()
  @Min(1)
  @Max(99)
  cantidad: number;
}
